use std::collections::BTreeMap;
use std::fs;

use filljournal_calc::{ContractSpec, Decimal, MonetaryAmount, Side};
use filljournal_import::{
    builtin_csv_mappings, get_builtin_csv_mapping, inspect_csv_source, ColumnRef,
    CompletedTradeCostAllocation, CostSignConvention, CsvFormatConfig, CsvImporter,
    CsvInspectOptions, CsvMappingProfile, DecimalSeparator, DstResolutionChoice, DuplicateStatus,
    ExecutionOrigin, ImportError, ImportInput, ImportPreviewOptions, ImportQuestion, Importer,
    InMemoryLookup, PreviewRowStatus, PreviewSimulation, RowMappingSpec, RowMode,
    ThousandsSeparator, TimestampConfig, TimezoneConfig,
};
use tempfile::TempDir;

fn synthetic_lookup() -> InMemoryLookup {
    let mut lookup = InMemoryLookup::new();
    lookup.add_account("DEMO-A");
    lookup.add_account("DEMO-B");
    lookup.add_contract(ContractSpec {
        contract: "SYN-IDX".to_string(),
        instrument: "SYN-IDX".to_string(),
        currency: "USD".to_string(),
        multiplier: Decimal::from_str_exact("5").expect("valid"),
    });
    lookup.add_contract(ContractSpec {
        contract: "SYN-EU".to_string(),
        instrument: "SYN-EU".to_string(),
        currency: "EUR".to_string(),
        multiplier: Decimal::from_str_exact("10").expect("valid"),
    });
    lookup
}

#[test]
fn contract_european_semicolon_comma_decimal_and_exact_text_precision() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let csv_path = temp_dir.path().join("synthetic_eu.csv");

    // UTF-8 BOM + semicolon delimiter + comma decimal + dot thousands grouping + missing fee.
    let mut content = String::from("\u{FEFF}");
    content.push_str(concat!(
        "execution_id;timestamp;timezone;account;instrument;side;quantity;price;commission;fee\r\n",
        "EU-001;05.01.2026 16:30:00;Europe/Helsinki;DEMO-A;SYN-EU;buy;2,5000000001;1.234,5678901234;1,35 €;0,45 €\r\n",
        "EU-002;05.01.2026 16:35:00;Europe/Helsinki;DEMO-A;SYN-EU;sell;2,5000000001;1.236,5678901234;1,35 €;\r\n",
    ));
    fs::write(&csv_path, content.as_bytes()).expect("write synthetic EU csv");

    let profile = get_builtin_csv_mapping("generic-executions-eu").expect("eu preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let preview = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("EU preview should succeed");

    assert_eq!(preview.importer_id, "csv");
    assert_eq!(preview.mapping_id, "generic-executions-eu");
    assert_eq!(preview.row_mode, RowMode::Execution);
    assert!(preview.ready_to_import);
    assert_eq!(preview.summary.total_data_rows, 2);
    assert_eq!(preview.summary.new_rows, 2);
    assert_eq!(preview.summary.invalid_rows, 0);
    assert_eq!(preview.summary.new_executions, 2);

    // Exact 10-decimal-place TEXT preservation (never binary f64 rounding).
    let first = &preview.candidate_fills[0];
    assert_eq!(first.source_line_number, 2);
    assert_eq!(first.origin, ExecutionOrigin::Execution);
    assert_eq!(first.timestamp_utc, "2026-01-05T14:30:00Z"); // Europe/Helsinki winter = UTC+2
    assert_eq!(first.quantity, "2.5000000001");
    assert_eq!(first.price, "1234.5678901234");
    assert_eq!(first.commission.as_deref(), Some("1.35"));
    assert_eq!(first.fee.as_deref(), Some("0.45"));

    // Omitted fee stays None (never coerced to 0) and propagates Unknown in simulation.
    let second = &preview.candidate_fills[1];
    assert_eq!(second.source_line_number, 3);
    assert_eq!(second.fee, None);

    match preview.simulation {
        PreviewSimulation::Calculated { output, .. } => {
            assert_eq!(output.trades.len(), 1);
            assert_eq!(output.trades[0].currency, "EUR");
            assert!(output.trades[0].has_missing_fee);
            assert_eq!(output.trades[0].realized_net_pnl, MonetaryAmount::Unknown);
        }
        other => panic!("expected Calculated simulation, got {other:?}"),
    }
}

#[test]
fn contract_completed_trade_rows_convert_into_deterministic_executions() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let csv_path = temp_dir.path().join("synthetic_completed_trades.csv");

    let csv_body = concat!(
        "trade_id,account_id,contract,direction,quantity,entry_time,entry_price,exit_time,exit_price,commission,fee\n",
        "TRD-01,DEMO-A,SYN-IDX,Long,2,2026-01-05T14:30:00Z,4200.25,2026-01-05T14:35:00Z,4204.25,1.01,0.50\n",
        "TRD-02,DEMO-A,SYN-IDX,Short,1,2026-01-05T15:00:00Z,4210.00,2026-01-05T15:00:00Z,4208.00,0.80,\n",
        "TRD-BAD,DEMO-A,SYN-IDX,Long,1,2026-01-05T16:00:00Z,4200.00,2026-01-05T15:59:00Z,4202.00,0.80,0.20\n",
    );
    fs::write(&csv_path, csv_body).expect("write completed trades csv");

    let profile = get_builtin_csv_mapping("generic-completed-trades").expect("trades preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let preview = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("completed trades preview");

    assert_eq!(preview.row_mode, RowMode::CompletedTrade);
    assert_eq!(preview.summary.total_data_rows, 3);
    assert_eq!(preview.summary.new_rows, 2);
    assert_eq!(preview.summary.invalid_rows, 1);
    assert_eq!(preview.summary.new_executions, 4);

    // Trade 1 (Long): Buy entry + Sell exit with exact odd-cent cost conservation (0.505 + 0.505 = 1.01).
    let t1_entry = &preview.rows[0].executions[0];
    let t1_exit = &preview.rows[0].executions[1];
    assert_eq!(t1_entry.origin, ExecutionOrigin::TradeEntry);
    assert_eq!(t1_entry.side, Side::Buy);
    assert_eq!(t1_entry.fill_id, "TRD-01:entry");
    assert_eq!(t1_entry.commission.as_deref(), Some("0.505"));
    assert_eq!(t1_entry.fee.as_deref(), Some("0.25"));
    assert_eq!(t1_exit.origin, ExecutionOrigin::TradeExit);
    assert_eq!(t1_exit.side, Side::Sell);
    assert_eq!(t1_exit.fill_id, "TRD-01:exit");
    assert_eq!(t1_exit.commission.as_deref(), Some("0.505"));
    assert_eq!(t1_exit.fee.as_deref(), Some("0.25"));

    // Trade 2 (Short, same-timestamp scalp): entry gets sequence 1, exit gets sequence 2; missing fee stays None.
    let t2_entry = &preview.rows[1].executions[0];
    let t2_exit = &preview.rows[1].executions[1];
    assert_eq!(t2_entry.side, Side::Sell);
    assert_eq!(t2_entry.sequence, Some(1));
    assert_eq!(t2_entry.fee, None);
    assert_eq!(t2_exit.side, Side::Buy);
    assert_eq!(t2_exit.sequence, Some(2));
    assert_eq!(t2_exit.fee, None);

    // Trade 3 (exit precedes entry): rejected with exact line number 4.
    assert_eq!(preview.rows[2].line_number, 4);
    assert_eq!(preview.rows[2].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[2].issues[0].field, "exitTimestamp");

    // Verify filljournal-calc simulation reconstructs exact P&L for both valid completed trades.
    match preview.simulation {
        PreviewSimulation::Calculated { output, .. } => {
            assert_eq!(output.trades.len(), 2);
            // Trade 1: Long 2 @ 4200.25 -> 4204.25, mult 5 => gross = 40; cost = 1.01 + 0.50 = 1.51 => net = 38.49
            assert_eq!(
                output.trades[0].realized_gross_pnl,
                Decimal::from_str_exact("40").expect("valid")
            );
            assert_eq!(
                output.trades[0].realized_net_pnl,
                MonetaryAmount::Known(Decimal::from_str_exact("38.49").expect("valid"))
            );
            // Trade 2: Short 1 @ 4210 -> 4208, mult 5 => gross = 10; fee missing => net unknown
            assert_eq!(
                output.trades[1].realized_gross_pnl,
                Decimal::from_str_exact("10").expect("valid")
            );
            assert_eq!(output.trades[1].realized_net_pnl, MonetaryAmount::Unknown);
        }
        other => panic!("expected Calculated simulation, got {other:?}"),
    }
}

#[test]
fn contract_invalid_rows_report_exact_physical_line_numbers_across_blank_and_multiline_records() {
    // Line 1: header
    // Line 2: valid row with quoted multiline order_id spanning lines 2-3
    // Line 4: blank line
    // Line 5: invalid negative quantity & malformed price
    // Line 6: extra unquoted comma (column width mismatch)
    // Line 7: sequence exceeding MAX_SAFE_SEQUENCE (2^53 - 1)
    // Line 8: valid row
    let csv_text = concat!(
        "fill_id,order_id,sequence,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "F-1,\"ORD\nMULTILINE\",1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200,0.50,0.20\n",
        "\n",
        "F-BAD1,O-2,2,2026-01-05T14:31:00Z,DEMO-A,SYN-IDX,buy,-3,not_a_price,0.50,0.20\n",
        "F-BAD2,O-3,3,2026-01-05T14:32:00Z,DEMO-A,SYN-IDX,buy,1,4,200.25,0.50,0.20\n",
        "F-BAD3,O-4,9007199254740993,2026-01-05T14:33:00Z,DEMO-A,SYN-IDX,sell,1,4205,0.50,0.20\n",
        "F-OK2,O-5,5,2026-01-05T14:34:00Z,DEMO-A,SYN-IDX,sell,1,4206,0.50,0.20\n",
    );

    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let preview = importer
        .preview(
            ImportInput::Bytes {
                label: "multiline_invalid.csv",
                bytes: csv_text.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview should report row issues without aborting");

    assert!(!preview.ready_to_import);
    assert_eq!(preview.summary.total_data_rows, 5);
    assert_eq!(preview.summary.new_rows, 1); // F-1 failed order_id because embedded newline is a control char!
    assert_eq!(preview.summary.invalid_rows, 4);

    // Line 2: embedded control char (\n) inside order_id rejected on line 2.
    assert_eq!(preview.rows[0].line_number, 2);
    assert_eq!(preview.rows[0].status, PreviewRowStatus::Invalid);

    // Line 5: after multiline record (lines 2-3) and blank line (line 4)!
    assert_eq!(preview.rows[1].line_number, 5);
    assert_eq!(preview.rows[1].status, PreviewRowStatus::Invalid);
    assert!(preview.rows[1]
        .issues
        .iter()
        .any(|i| i.line_number == 5 && i.field == "quantity"));
    assert!(preview.rows[1]
        .issues
        .iter()
        .any(|i| i.line_number == 5 && i.field == "price"));

    // Line 6: extra unquoted comma (12 columns vs 11 header columns).
    assert_eq!(preview.rows[2].line_number, 6);
    assert_eq!(preview.rows[2].status, PreviewRowStatus::Invalid);
    assert!(preview.rows[2].issues[0]
        .message
        .contains("expected 11 column(s)"));

    // Line 7: unsafe JavaScript integer sequence.
    assert_eq!(preview.rows[3].line_number, 7);
    assert_eq!(preview.rows[3].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[3].issues[0].field, "sequence");

    // Line 8: valid row parsed cleanly after all invalid rows.
    assert_eq!(preview.rows[4].line_number, 8);
    assert_eq!(preview.rows[4].status, PreviewRowStatus::New);
    assert_eq!(preview.rows[4].executions[0].fill_id, "F-OK2");

    // Also verify invalid UTF-8 bytes on line 3 report line 3 without aborting line 4.
    let mut bad_utf8: Vec<u8> = Vec::new();
    bad_utf8.extend_from_slice(b"fill_id,timestamp,account_id,contract,side,quantity,price\n");
    bad_utf8.extend_from_slice(b"U-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200\n");
    bad_utf8.extend_from_slice(b"U-\xFF,2026-01-05T14:31:00Z,DEMO-A,SYN-IDX,buy,1,4201\n");
    bad_utf8.extend_from_slice(b"U-3,2026-01-05T14:32:00Z,DEMO-A,SYN-IDX,sell,1,4202\n");

    let utf8_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "bad_utf8.csv",
                bytes: &bad_utf8,
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("invalid UTF-8 row should be reported rather than aborting");
    assert_eq!(utf8_preview.summary.total_data_rows, 3);
    assert_eq!(utf8_preview.summary.new_rows, 2);
    assert_eq!(utf8_preview.summary.invalid_rows, 1);
    assert_eq!(utf8_preview.rows[1].line_number, 3);
    assert_eq!(utf8_preview.rows[1].status, PreviewRowStatus::Invalid);
    assert_eq!(utf8_preview.rows[2].line_number, 4);
    assert_eq!(utf8_preview.rows[2].status, PreviewRowStatus::New);
}

#[test]
fn contract_ambiguous_timezones_and_dst_transitions_prompt_user_and_resolve_on_repreview() {
    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Part A: Naive timestamps without timezone -> asks MissingTimezone -> answered with America/New_York
    // -> reveals both fall-back fold (2026-11-01 01:30:00) AND spring-forward gap (2026-03-08 02:30:00)!
    let dst_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "DST-NORMAL,2026-01-05 09:30:00,DEMO-A,SYN-IDX,buy,1,4200,0.50,0.20\n",
        "DST-FOLD,2026-11-01 01:30:00,DEMO-A,SYN-IDX,buy,1,4201,0.50,0.20\n",
        "DST-GAP,2026-03-08 02:30:00,DEMO-A,SYN-IDX,sell,1,4202,0.50,0.20\n",
    );

    // Pass 1: No timezone provided -> asks user for MissingTimezone.
    let pass1 = importer
        .preview(
            ImportInput::Bytes {
                label: "dst_test.csv",
                bytes: dst_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("pass 1 preview");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.needs_user_input_rows, 3);
    assert_eq!(pass1.questions.len(), 1);
    assert!(matches!(
        &pass1.questions[0],
        ImportQuestion::MissingTimezone {
            affected_line_numbers,
            ..
        } if affected_line_numbers == &vec![2, 3, 4]
    ));

    // Pass 2: User selects America/New_York -> line 2 resolves, line 3 asks DST fold, line 4 asks DST gap.
    let pass2 = importer
        .preview(
            ImportInput::Bytes {
                label: "dst_test.csv",
                bytes: dst_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                timezone_override: Some("America/New_York".to_string()),
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 preview");
    assert!(!pass2.ready_to_import);
    assert_eq!(pass2.summary.new_rows, 1);
    assert_eq!(pass2.summary.needs_user_input_rows, 2);
    assert_eq!(pass2.questions.len(), 2);
    assert_eq!(
        pass2.rows[0].executions[0].timestamp_utc,
        "2026-01-05T14:30:00Z"
    );
    assert!(matches!(
        &pass2.questions[0],
        ImportQuestion::AmbiguousDstTransition {
            question_id,
            line_number: 3,
            ..
        } if question_id == "dst-fold:line-3:timestamp"
    ));
    assert!(matches!(
        &pass2.questions[1],
        ImportQuestion::NonExistentDstTransition {
            question_id,
            line_number: 4,
            ..
        } if question_id == "dst-gap:line-4:timestamp"
    ));

    // Pass 3: User answers both DST transition questions explicitly -> all 3 rows resolve!
    let mut dst_resolutions = BTreeMap::new();
    dst_resolutions.insert(
        "dst-fold:line-3:timestamp".to_string(),
        DstResolutionChoice::Later, // EST (-05:00) -> 06:30:00Z
    );
    dst_resolutions.insert(
        "dst-gap:line-4:timestamp".to_string(),
        DstResolutionChoice::PreTransitionOffset, // EST (-05:00) -> 07:30:00Z
    );
    let pass3 = importer
        .preview(
            ImportInput::Bytes {
                label: "dst_test.csv",
                bytes: dst_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                timezone_override: Some("America/New_York".to_string()),
                dst_resolutions,
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 3 preview");
    assert!(pass3.ready_to_import);
    assert!(pass3.questions.is_empty());
    assert_eq!(pass3.summary.new_executions, 3);
    assert_eq!(
        pass3.candidate_fills[1].timestamp_utc,
        "2026-11-01T06:30:00Z"
    );
    assert_eq!(
        pass3.candidate_fills[2].timestamp_utc,
        "2026-03-08T07:30:00Z"
    );

    // Part B: Ambiguous timezone abbreviation ("CST") asks user and resolves once answered.
    let abbr_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "ABBR-1,2026-01-05 09:30:00 CST,DEMO-A,SYN-IDX,buy,1,4200,0.50,0.20\n",
    );
    let abbr_pass1 = importer
        .preview(
            ImportInput::Bytes {
                label: "abbr.csv",
                bytes: abbr_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("abbr pass 1");
    assert!(!abbr_pass1.ready_to_import);
    assert!(matches!(
        &abbr_pass1.questions[0],
        ImportQuestion::AmbiguousTimezoneAbbreviation {
            abbreviation,
            affected_line_numbers,
            ..
        } if abbreviation == "CST" && affected_line_numbers == &vec![2]
    ));

    let mut abbrev_answers = BTreeMap::new();
    abbrev_answers.insert("CST".to_string(), "Asia/Shanghai".to_string());
    let abbr_pass2 = importer
        .preview(
            ImportInput::Bytes {
                label: "abbr.csv",
                bytes: abbr_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: abbrev_answers,
                ..Default::default()
            },
            &lookup,
        )
        .expect("abbr pass 2");
    assert!(abbr_pass2.ready_to_import);
    assert_eq!(
        abbr_pass2.candidate_fills[0].timestamp_utc,
        "2026-01-05T01:30:00Z"
    );
}

#[test]
fn contract_duplicate_detection_is_strictly_per_account_not_cross_account() {
    let mut lookup = synthetic_lookup();
    // Seed existing fill EXEC-100 strictly on DEMO-A.
    lookup.add_existing_fill_key("DEMO-A", "SYN-IDX", "EXEC-100");

    let csv_text = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "EXEC-100,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200,0.50,0.20\n",
        "EXEC-100,2026-01-05T14:30:00Z,DEMO-B,SYN-IDX,buy,1,4200,0.50,0.20\n",
        "EXEC-200,2026-01-05T14:31:00Z,DEMO-A,SYN-IDX,buy,1,4201,0.50,0.20\n",
        "EXEC-200,2026-01-05T14:31:00Z,DEMO-B,SYN-IDX,buy,1,4201,0.50,0.20\n",
        "EXEC-200,2026-01-05T14:31:00Z,DEMO-A,SYN-IDX,buy,1,4201,0.50,0.20\n",
    );

    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let importer = CsvImporter::new();
    let preview = importer
        .preview(
            ImportInput::Bytes {
                label: "per_account_dups.csv",
                bytes: csv_text.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("per-account duplicate preview");

    assert_eq!(preview.summary.total_data_rows, 5);
    assert_eq!(preview.summary.new_executions, 3);
    assert_eq!(preview.summary.duplicate_in_database_executions, 1);
    assert_eq!(preview.summary.duplicate_in_file_executions, 1);

    // Line 2 (DEMO-A, EXEC-100): duplicate in DB.
    assert_eq!(
        preview.rows[0].executions[0].duplicate_status,
        DuplicateStatus::ExistingInDatabase
    );
    // Line 3 (DEMO-B, EXEC-100): SAME identifier on different account => NEW (NOT duplicate!).
    assert_eq!(
        preview.rows[1].executions[0].duplicate_status,
        DuplicateStatus::New
    );
    // Line 4 (DEMO-A, EXEC-200): NEW.
    assert_eq!(
        preview.rows[2].executions[0].duplicate_status,
        DuplicateStatus::New
    );
    // Line 5 (DEMO-B, EXEC-200): SAME identifier on different account => NEW (NOT duplicate!).
    assert_eq!(
        preview.rows[3].executions[0].duplicate_status,
        DuplicateStatus::New
    );
    // Line 6 (DEMO-A, EXEC-200): repeated on same account => DuplicateInFile referencing line 4!
    assert_eq!(
        preview.rows[4].executions[0].duplicate_status,
        DuplicateStatus::DuplicateInFile {
            first_line_number: 4
        }
    );
}

#[test]
fn contract_file_size_limit_rejects_oversized_file_and_bytes() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let big_csv = temp_dir.path().join("oversized.csv");
    let payload = "fill_id,timestamp,account_id,contract,side,quantity,price\n".repeat(20);
    fs::write(&big_csv, &payload).expect("write temp csv");

    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // File exceeding custom limit fails with FileTooLarge.
    let err = importer
        .preview(
            ImportInput::FilePath(&big_csv),
            &profile,
            &ImportPreviewOptions {
                max_file_bytes: Some(128),
                ..Default::default()
            },
            &lookup,
        )
        .expect_err("oversized file must be rejected");
    assert!(matches!(
        err,
        ImportError::FileTooLarge {
            actual_bytes,
            max_bytes: 128
        } if actual_bytes == payload.len() as u64
    ));

    // Bytes exceeding limit fails with FileTooLarge.
    let bytes_err = importer
        .preview(
            ImportInput::Bytes {
                label: "inline_big.csv",
                bytes: payload.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                max_file_bytes: Some(64),
                ..Default::default()
            },
            &lookup,
        )
        .expect_err("oversized bytes must be rejected");
    assert!(matches!(
        bytes_err,
        ImportError::FileTooLarge { max_bytes: 64, .. }
    ));

    // Exact boundary passes size check cleanly.
    let minimal_csv =
        "fill_id,timestamp,account_id,contract,side,quantity,price\nF-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,100\n";
    let ok = importer
        .preview(
            ImportInput::Bytes {
                label: "exact_limit.csv",
                bytes: minimal_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                max_file_bytes: Some(minimal_csv.len() as u64),
                ..Default::default()
            },
            &lookup,
        )
        .expect("exact size limit should succeed");
    assert_eq!(ok.file_size_bytes, minimal_csv.len() as u64);
    assert_eq!(ok.max_file_bytes, minimal_csv.len() as u64);
    assert_eq!(ok.summary.new_executions, 1);
}

#[test]
fn contract_declarative_custom_json_supports_tab_delimiter_headerless_separate_date_time_and_negative_costs(
) {
    let custom_json = r##"{
        "schemaVersion": 1,
        "mappingId": "synthetic-tsv-headerless",
        "name": "Synthetic Tab-Delimited Headerless",
        "description": "Custom declarative JSON profile with tab delimiter, preamble skip, separate date/time columns, and negative cost notation.",
        "rowMode": "execution",
        "csv": {
            "delimiter": "\t",
            "quoteChar": "\"",
            "hasHeader": false,
            "skipRows": 1,
            "trimFields": true,
            "ignoreEmptyRows": true,
            "commentPrefix": "#"
        },
        "numberFormat": {
            "decimalSeparator": ".",
            "thousandsSeparator": ",",
            "currencySymbols": ["$"],
            "allowParenthesesNegative": true,
            "costSignConvention": "negativeAsCost"
        },
        "timestamp": {
            "formats": ["%m/%d/%Y %I:%M:%S %p"],
            "timezone": { "mode": "iana", "timezone": "America/New_York" }
        },
        "defaults": {
            "accountId": "DEMO-A",
            "contract": null
        },
        "columns": {
            "date": { "index": 0 },
            "time": { "index": 1 },
            "contract": { "index": 2 },
            "side": { "index": 3 },
            "quantity": { "index": 4 },
            "price": { "index": 5 },
            "commission": { "index": 6 },
            "fee": { "index": 7 }
        }
    }"##;

    let profile = CsvMappingProfile::from_json_str(custom_json).expect("valid custom JSON");
    assert_eq!(
        profile.number_format.decimal_separator,
        DecimalSeparator::Dot
    );
    assert_eq!(
        profile.number_format.thousands_separator,
        Some(ThousandsSeparator::Comma)
    );
    assert_eq!(
        profile.number_format.cost_sign_convention,
        CostSignConvention::NegativeAsCost
    );
    assert!(matches!(
        profile.timestamp.timezone,
        TimezoneConfig::Iana { .. }
    ));

    // Line 1: preamble row skipped
    // Line 2: comment line skipped
    // Line 3: valid tab-delimited row with 12-hour AM/PM time and ($0.50) negative cost
    let tsv = concat!(
        "SYNTHETIC EXPORT REPORT\n",
        "# comment line\n",
        "01/05/2026\t09:30:00 AM\tSYN-IDX\tBOT\t2\t$4,200.50\t-$1.20\t($0.40)\n",
    );

    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();
    let preview = importer
        .preview(
            ImportInput::Bytes {
                label: "synthetic.tsv",
                bytes: tsv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("custom TSV preview");

    assert!(preview.ready_to_import);
    assert_eq!(preview.summary.total_data_rows, 1);
    let exec = &preview.candidate_fills[0];
    assert_eq!(exec.source_line_number, 3);
    assert_eq!(exec.account_id, "DEMO-A");
    assert_eq!(exec.contract, "SYN-IDX");
    assert_eq!(exec.side, Side::Buy);
    assert_eq!(exec.timestamp_utc, "2026-01-05T14:30:00Z");
    assert_eq!(exec.price, "4200.50");
    assert_eq!(exec.commission.as_deref(), Some("1.20"));
    assert_eq!(exec.fee.as_deref(), Some("0.40"));
    assert!(
        exec.fill_id.starts_with("csv:"),
        "omitted fill_id should derive deterministic fingerprint"
    );

    // Ensure all built-in mappings load cleanly and have distinct IDs.
    let presets = builtin_csv_mappings();
    assert_eq!(presets.len(), 3);
    for p in &presets {
        if let RowMappingSpec::CompletedTrade {
            cost_allocation,
            columns,
            ..
        } = &p.row_spec
        {
            assert_eq!(*cost_allocation, CompletedTradeCostAllocation::SplitEvenly);
            assert_eq!(
                columns.direction,
                ColumnRef::Header("direction".to_string())
            );
        }
    }
    let _ = TimestampConfig {
        formats: vec!["rfc3339".to_string()],
        timezone: TimezoneConfig::RequireExplicit,
    };
}

#[test]
fn contract_equivalent_decimal_representations_share_synthetic_duplicate_identity_per_account() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let exec_csv_path = temp_dir.path().join("equiv_decimals_exec.csv");
    let exec_csv = concat!(
        "timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100,0.5,0\n",
        "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1.0,100.00,0.50,0.00\n",
        "2026-01-05T12:00:00Z,DEMO-B,SYN-IDX,buy,1.00,100.0,0.500,0.0\n",
    );
    fs::write(&exec_csv_path, exec_csv).expect("write synthetic exec csv");

    let exec_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let preview = importer
        .preview(
            ImportInput::FilePath(&exec_csv_path),
            &exec_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview equivalent decimals");

    assert_eq!(preview.summary.total_data_rows, 3);
    assert_eq!(preview.summary.new_executions, 2);
    assert_eq!(preview.summary.duplicate_in_file_executions, 1);
    assert_eq!(
        preview.rows[0].executions[0].fill_id,
        preview.rows[1].executions[0].fill_id
    );
    assert_eq!(
        preview.rows[1].executions[0].duplicate_status,
        DuplicateStatus::DuplicateInFile {
            first_line_number: 2
        }
    );
    // Same synthetic identity on DEMO-B must NOT be treated as a duplicate.
    assert_eq!(
        preview.rows[2].executions[0].duplicate_status,
        DuplicateStatus::New
    );

    // Completed trade rows without trade_id must also normalize decimals for synthetic identity.
    let trade_csv_path = temp_dir.path().join("equiv_decimals_trades.csv");
    let trade_csv = concat!(
        "account_id,contract,direction,quantity,entry_time,entry_price,exit_time,exit_price,commission,fee\n",
        "DEMO-A,SYN-IDX,Long,1,2026-01-05T12:00:00Z,100,2026-01-05T12:05:00Z,105,1,0.5\n",
        "DEMO-A,SYN-IDX,Long,1.0,2026-01-05T12:00:00Z,100.00,2026-01-05T12:05:00Z,105.0,1.00,0.50\n",
        "DEMO-B,SYN-IDX,Long,1.00,2026-01-05T12:00:00Z,100.0,2026-01-05T12:05:00Z,105.00,1.0,0.500\n",
    );
    fs::write(&trade_csv_path, trade_csv).expect("write synthetic trades csv");

    let trade_profile =
        get_builtin_csv_mapping("generic-completed-trades").expect("completed trades preset");
    let trade_preview = importer
        .preview(
            ImportInput::FilePath(&trade_csv_path),
            &trade_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview equivalent decimal completed trades");

    assert_eq!(trade_preview.summary.total_data_rows, 3);
    assert_eq!(trade_preview.summary.new_rows, 2);
    assert_eq!(trade_preview.summary.duplicate_rows, 1);
    assert_eq!(trade_preview.summary.new_executions, 4);
    assert_eq!(trade_preview.summary.duplicate_in_file_executions, 2);
    assert_eq!(
        trade_preview.rows[1].executions[0].duplicate_status,
        DuplicateStatus::DuplicateInFile {
            first_line_number: 2
        }
    );
    assert_eq!(
        trade_preview.rows[2].executions[0].duplicate_status,
        DuplicateStatus::New
    );
}

#[test]
fn contract_unterminated_and_malformed_quoted_fields_are_rejected_with_line_number() {
    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Case 1: Unterminated quoted field on line 2 at EOF.
    let unterminated_eof = concat!(
        "timestamp,account_id,contract,side,quantity,price\n",
        "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,\"100",
    );
    let preview = importer
        .preview(
            ImportInput::Bytes {
                label: "unterminated.csv",
                bytes: unterminated_eof.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview should report invalid row rather than panic");

    assert!(!preview.ready_to_import);
    assert_eq!(preview.summary.total_data_rows, 1);
    assert_eq!(preview.summary.new_executions, 0);
    assert_eq!(preview.summary.invalid_rows, 1);
    assert_eq!(preview.rows[0].line_number, 2);
    assert_eq!(preview.rows[0].status, PreviewRowStatus::Invalid);
    assert!(
        preview.rows[0].issues[0]
            .message
            .contains("unterminated quoted field"),
        "unexpected error message: {}",
        preview.rows[0].issues[0].message
    );

    // Case 2: Valid line 2 followed by unterminated quoted field on line 3.
    let valid_then_unterminated = concat!(
        "timestamp,account_id,contract,side,quantity,price\n",
        "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,\"100\"\n",
        "2026-01-05T12:01:00Z,DEMO-A,SYN-IDX,sell,1,\"105\n",
    );
    let preview2 = importer
        .preview(
            ImportInput::Bytes {
                label: "valid_then_unterminated.csv",
                bytes: valid_then_unterminated.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview line 2 valid and line 3 invalid");
    assert!(!preview2.ready_to_import);
    assert_eq!(preview2.summary.new_rows, 1);
    assert_eq!(preview2.summary.invalid_rows, 1);
    assert_eq!(preview2.rows[0].line_number, 2);
    assert_eq!(preview2.rows[0].status, PreviewRowStatus::New);
    assert_eq!(preview2.rows[1].line_number, 3);
    assert_eq!(preview2.rows[1].status, PreviewRowStatus::Invalid);
    assert!(preview2.rows[1].issues[0]
        .message
        .contains("unterminated quoted field"));

    // Case 3: Trailing characters after a closing quote.
    let trailing_after_quote = concat!(
        "timestamp,account_id,contract,side,quantity,price\n",
        "2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,\"100\"extra\n",
    );
    let preview3 = importer
        .preview(
            ImportInput::Bytes {
                label: "trailing_after_quote.csv",
                bytes: trailing_after_quote.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview trailing text after closing quote");
    assert!(!preview3.ready_to_import);
    assert_eq!(preview3.summary.invalid_rows, 1);
    assert_eq!(preview3.rows[0].line_number, 2);
    assert_eq!(preview3.rows[0].status, PreviewRowStatus::Invalid);
    assert!(preview3.rows[0].issues[0]
        .message
        .contains("after closing quote"));
}

#[test]
fn contract_missing_timezone_resolves_custom_iana_timezone_and_half_hour_utc_offset() {
    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let naive_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "IND-1,2026-01-05 09:30:00,DEMO-A,SYN-IDX,buy,1,4200\n",
    );

    let with_iana = importer
        .preview(
            ImportInput::Bytes {
                label: "kolkata.csv",
                bytes: naive_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                timezone_override: Some("Asia/Kolkata".to_string()),
                ..Default::default()
            },
            &lookup,
        )
        .expect("Asia/Kolkata override should resolve");
    assert!(with_iana.ready_to_import);
    assert_eq!(
        with_iana.candidate_fills[0].timestamp_utc,
        "2026-01-05T04:00:00Z"
    );

    let with_offset = importer
        .preview(
            ImportInput::Bytes {
                label: "offset_plus_0530.csv",
                bytes: naive_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions {
                timezone_override: Some("+05:30".to_string()),
                ..Default::default()
            },
            &lookup,
        )
        .expect("+05:30 override should resolve");
    assert!(with_offset.ready_to_import);
    assert_eq!(
        with_offset.candidate_fills[0].timestamp_utc,
        "2026-01-05T04:00:00Z"
    );
}

#[test]
fn contract_explicit_utc_offsets_are_never_discarded_across_format_tokens() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Case 1: `%+` format with default timezone UTC and explicit `+05:30` offset.
    let mut plus_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    plus_profile.timestamp = TimestampConfig {
        formats: vec!["%+".to_string()],
        timezone: TimezoneConfig::Iana {
            timezone: "UTC".to_string(),
        },
    };
    let plus_csv_path = temp_dir.path().join("explicit_offset_plus.csv");
    fs::write(
        &plus_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "OFF-1,2026-01-01T10:00:00+05:30,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write %+ csv");

    let plus_preview = importer
        .preview(
            ImportInput::FilePath(&plus_csv_path),
            &plus_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("%+ preview should succeed");
    assert!(plus_preview.ready_to_import);
    assert_eq!(
        plus_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );

    // Case 2: Other offset specifiers (`%::z`, `%#z`, `%z`), attached offset without format token, and `%s` epoch.
    let mut multi_offset_profile =
        get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    multi_offset_profile.timestamp = TimestampConfig {
        formats: vec![
            "%Y-%m-%d %H:%M:%S %::z".to_string(),
            "%Y-%m-%d %H:%M:%S %#z".to_string(),
            "%a, %d %b %Y %H:%M:%S %z".to_string(),
            "%Y-%m-%dT%H:%M:%S".to_string(),
            "%s".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "UTC".to_string(),
        },
    };
    let multi_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "OFF-DC,2026-01-01 10:00:00 +05:30,DEMO-A,SYN-IDX,buy,1,4200\n",
        "OFF-HZ,2026-01-01 10:00:00 +05,DEMO-A,SYN-IDX,buy,1,4200\n",
        "OFF-RFC2822,\"Thu, 01 Jan 2026 10:00:00 +0530\",DEMO-A,SYN-IDX,buy,1,4200\n",
        "OFF-ATT,2026-01-01T10:00:00+05:30,DEMO-A,SYN-IDX,buy,1,4200\n",
        "OFF-EP,1767261600,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let multi_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "multi_offsets.csv",
                bytes: multi_csv.as_bytes(),
            },
            &multi_offset_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("multi-offset preview should succeed");
    assert!(
        multi_preview.ready_to_import,
        "expected ready_to_import, got rows={:?} questions={:?}",
        multi_preview.rows, multi_preview.questions
    );
    assert_eq!(
        multi_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        multi_preview.candidate_fills[1].timestamp_utc,
        "2026-01-01T05:00:00Z"
    );
    assert_eq!(
        multi_preview.candidate_fills[2].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        multi_preview.candidate_fills[3].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        multi_preview.candidate_fills[4].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );

    // Case 3: `%Z` format token must be rejected during mapping validation so it can never discard offsets/names.
    let mut bad_z_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    bad_z_profile.timestamp.formats = vec!["%Y-%m-%d %H:%M:%S %Z".to_string()];
    let err = bad_z_profile
        .validate()
        .expect_err("%Z format must be rejected by mapping validation");
    assert!(matches!(
        err,
        ImportError::InvalidMapping {
            field: "timestamp.formats",
            ..
        }
    ));
}

#[test]
fn contract_completed_trades_with_distinct_order_ids_are_not_duplicates() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let csv_path = temp_dir.path().join("completed_trades_order_ids.csv");

    let mapping_json = r#"{
        "schemaVersion": 1,
        "mappingId": "completed-trades-with-orders",
        "name": "Completed Trades With Entry/Exit Order IDs",
        "rowMode": "completedTrade",
        "timestamp": {
            "formats": ["rfc3339"],
            "timezone": { "mode": "requireExplicit" }
        },
        "columns": {
            "accountId": { "header": "account_id" },
            "contract": { "header": "contract" },
            "direction": { "header": "direction" },
            "quantity": { "header": "quantity" },
            "entryTimestamp": { "header": "entry_time" },
            "exitTimestamp": { "header": "exit_time" },
            "entryPrice": { "header": "entry_price" },
            "exitPrice": { "header": "exit_price" },
            "entryOrderId": { "header": "eo" },
            "exitOrderId": { "header": "xo" }
        }
    }"#;
    let profile = CsvMappingProfile::from_json_str(mapping_json).expect("valid mapping");

    // Line 2 & 3: same account/contract/timestamps/prices, distinct eo/xo => 4 new executions.
    // Line 4: same eo/xo as line 2 with equivalent decimal scale (1.0, 10.00, 11.00) => duplicate of line 2.
    // Line 5: same eo/xo as line 2 on account DEMO-B => 2 new executions (account separation preserved).
    let csv_body = concat!(
        "account_id,contract,direction,quantity,entry_time,exit_time,entry_price,exit_price,eo,xo\n",
        "DEMO-A,SYN-IDX,long,1,2026-01-01T10:00:00Z,2026-01-01T11:00:00Z,10,11,E1,X1\n",
        "DEMO-A,SYN-IDX,long,1,2026-01-01T10:00:00Z,2026-01-01T11:00:00Z,10,11,E2,X2\n",
        "DEMO-A,SYN-IDX,long,1.0,2026-01-01T10:00:00Z,2026-01-01T11:00:00Z,10.00,11.00,E1,X1\n",
        "DEMO-B,SYN-IDX,long,1,2026-01-01T10:00:00Z,2026-01-01T11:00:00Z,10,11,E1,X1\n",
    );
    fs::write(&csv_path, csv_body).expect("write completed trades with order ids csv");

    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();
    let preview = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview completed trades with order ids");

    assert!(preview.ready_to_import);
    assert_eq!(preview.summary.total_data_rows, 4);
    assert_eq!(preview.summary.new_rows, 3);
    assert_eq!(preview.summary.duplicate_rows, 1);
    assert_eq!(preview.summary.new_executions, 6);
    assert_eq!(preview.summary.duplicate_in_file_executions, 2);

    assert_ne!(
        preview.rows[0].executions[0].fill_id,
        preview.rows[1].executions[0].fill_id
    );
    assert_eq!(preview.rows[0].status, PreviewRowStatus::New);
    assert_eq!(preview.rows[1].status, PreviewRowStatus::New);
    assert_eq!(preview.rows[2].status, PreviewRowStatus::Duplicate);
    assert_eq!(
        preview.rows[2].executions[0].duplicate_status,
        DuplicateStatus::DuplicateInFile {
            first_line_number: 2
        }
    );
    assert_eq!(preview.rows[3].status, PreviewRowStatus::New);
}

#[test]
fn contract_literal_utc_markers_and_rfc3339_negative_zero_preserve_utc_over_default_timezone() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Case 1: Custom format consuming literal `Z` (`%Y-%m-%dT%H:%M:%SZ`) with default America/New_York
    // must keep 2026-01-01T10:00:00Z instead of shifting +5h to 15:00:00Z.
    let mut literal_z_profile =
        get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    literal_z_profile.timestamp = TimestampConfig {
        formats: vec![
            "%Y-%m-%dT%H:%M:%SZ".to_string(),
            "%Y-%m-%dT%H:%M:%S.000Z".to_string(),
            "%Y-%m-%d %H:%M:%S UTC".to_string(),
            "%Y-%m-%d %H:%M:%S GMT".to_string(),
            "%Y-%m-%dT%H:%M:%S+05:30".to_string(),
            "%Y-%m-%dT%H:%M:%S".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let literal_csv_path = temp_dir.path().join("literal_utc_markers.csv");
    fs::write(
        &literal_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "LIT-Z,2026-01-01T10:00:00Z,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LIT-MS-Z,2026-01-01T10:00:00.000Z,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LIT-UTC,2026-01-01 10:00:00 UTC,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LIT-GMT,2026-01-01 10:00:00 GMT,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LIT-OFF,2026-01-01T10:00:00+05:30,DEMO-A,SYN-IDX,buy,1,4200\n",
            "ATT-NEG0,2026-01-01T10:00:00-00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "NAIVE-NY,2026-01-01T10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write literal markers csv");

    let literal_preview = importer
        .preview(
            ImportInput::FilePath(&literal_csv_path),
            &literal_z_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("literal marker preview should succeed");
    assert!(
        literal_preview.ready_to_import,
        "unexpected non-ready preview: rows={:?} questions={:?}",
        literal_preview.rows, literal_preview.questions
    );
    assert!(literal_preview.questions.is_empty());
    assert_eq!(
        literal_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        literal_preview.candidate_fills[1].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        literal_preview.candidate_fills[2].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        literal_preview.candidate_fills[3].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        literal_preview.candidate_fills[4].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        literal_preview.candidate_fills[5].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    // Truly naive timestamp without explicit UTC/offset still uses default America/New_York (EST -05:00).
    assert_eq!(
        literal_preview.candidate_fills[6].timestamp_utc,
        "2026-01-01T15:00:00Z"
    );

    // Case 2: RFC 3339 `-00:00` via `%+` and `rfc3339` with default America/New_York
    // must keep 2026-01-01T10:00:00Z without shifting or prompting.
    for fmt in ["%+", "rfc3339"] {
        let mut neg_zero_profile =
            get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
        neg_zero_profile.timestamp = TimestampConfig {
            formats: vec![fmt.to_string()],
            timezone: TimezoneConfig::Iana {
                timezone: "America/New_York".to_string(),
            },
        };
        let csv_body = concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "NEG0-1,2026-01-01T10:00:00-00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        );
        let preview = importer
            .preview(
                ImportInput::Bytes {
                    label: "rfc3339_neg_zero.csv",
                    bytes: csv_body.as_bytes(),
                },
                &neg_zero_profile,
                &ImportPreviewOptions::default(),
                &lookup,
            )
            .expect("rfc3339 -00:00 preview should succeed");
        assert!(
            preview.ready_to_import,
            "format {fmt} should be ready_to_import, got {:?}",
            preview.questions
        );
        assert!(preview.questions.is_empty());
        assert_eq!(
            preview.candidate_fills[0].timestamp_utc, "2026-01-01T10:00:00Z",
            "format {fmt} must preserve UTC instant for RFC 3339 -00:00"
        );
    }
}

#[test]
fn contract_ambiguous_and_unknown_abbreviations_prompt_user_while_malformed_tokens_reject() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let mut profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    profile.timestamp = TimestampConfig {
        formats: vec!["%Y-%m-%d %H:%M:%S".to_string()],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };

    // Case 1: AMT (Armenia Time vs Amazon Time) and an unknown 3-letter abbreviation QXT
    // both prompt the user instead of rejecting or applying default America/New_York.
    let abbr_csv_path = temp_dir.path().join("abbreviations.csv");
    fs::write(
        &abbr_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "ABBR-AMT,2026-01-01 10:00:00 AMT,DEMO-A,SYN-IDX,buy,1,4200\n",
            "ABBR-QXT,2026-01-01 10:00:00 QXT,DEMO-A,SYN-IDX,sell,1,4201\n",
        ),
    )
    .expect("write abbreviation csv");

    let pass1 = importer
        .preview(
            ImportInput::FilePath(&abbr_csv_path),
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("pass 1 abbreviation preview");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.invalid_rows, 0);
    assert_eq!(pass1.summary.needs_user_input_rows, 2);
    assert_eq!(pass1.questions.len(), 2);

    let amt_q = pass1.questions.iter().find_map(|q| match q {
        ImportQuestion::AmbiguousTimezoneAbbreviation {
            abbreviation,
            candidates,
            affected_line_numbers,
            ..
        } if abbreviation == "AMT" => Some((candidates, affected_line_numbers)),
        _ => None,
    });
    let (amt_candidates, amt_lines) = amt_q.expect("expected AMT abbreviation question");
    assert_eq!(amt_lines, &vec![2]);
    assert!(amt_candidates.iter().any(|c| c.value == "Asia/Yerevan"));
    assert!(amt_candidates.iter().any(|c| c.value == "America/Manaus"));

    let qxt_q = pass1.questions.iter().any(|q| {
        matches!(
            q,
            ImportQuestion::AmbiguousTimezoneAbbreviation {
                abbreviation,
                affected_line_numbers,
                ..
            } if abbreviation == "QXT" && affected_line_numbers == &vec![3]
        )
    });
    assert!(qxt_q, "expected QXT question for unknown abbreviation");

    // Resolve AMT as Armenia Time (UTC+04:00) and QXT as +03:30.
    let mut answers_armenia = BTreeMap::new();
    answers_armenia.insert("AMT".to_string(), "Asia/Yerevan".to_string());
    answers_armenia.insert("QXT".to_string(), "+03:30".to_string());
    let pass2_armenia = importer
        .preview(
            ImportInput::FilePath(&abbr_csv_path),
            &profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: answers_armenia,
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 Armenia resolution");
    assert!(pass2_armenia.ready_to_import);
    assert_eq!(
        pass2_armenia.candidate_fills[0].timestamp_utc,
        "2026-01-01T06:00:00Z"
    );
    assert_eq!(
        pass2_armenia.candidate_fills[1].timestamp_utc,
        "2026-01-01T06:30:00Z"
    );

    // Resolve AMT as Amazon Time (UTC-04:00).
    let mut answers_amazon = BTreeMap::new();
    answers_amazon.insert("AMT".to_string(), "America/Manaus".to_string());
    answers_amazon.insert("QXT".to_string(), "Asia/Tokyo".to_string());
    let pass2_amazon = importer
        .preview(
            ImportInput::FilePath(&abbr_csv_path),
            &profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: answers_amazon,
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 Amazon resolution");
    assert!(pass2_amazon.ready_to_import);
    assert_eq!(
        pass2_amazon.candidate_fills[0].timestamp_utc,
        "2026-01-01T14:00:00Z"
    );
    assert_eq!(
        pass2_amazon.candidate_fills[1].timestamp_utc,
        "2026-01-01T01:00:00Z"
    );

    // Case 2: Malformed timezone tokens must still be rejected as invalid rows with line numbers.
    let malformed_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "BAD-1,2026-01-01 10:00:00 bad-tz,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-2,2026-01-01 10:00:00 Mars/Olympus,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-3,2026-01-01 10:00:00 12345,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-4,2026-01-01 10:00:00 TOOLONG,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let bad_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "malformed_tz.csv",
                bytes: malformed_csv.as_bytes(),
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("malformed tz preview");
    assert!(!bad_preview.ready_to_import);
    assert!(bad_preview.questions.is_empty());
    assert_eq!(bad_preview.summary.invalid_rows, 4);
    assert_eq!(bad_preview.rows[0].line_number, 2);
    assert_eq!(bad_preview.rows[1].line_number, 3);
    assert_eq!(bad_preview.rows[2].line_number, 4);
    assert_eq!(bad_preview.rows[3].line_number, 5);
}

#[test]
fn contract_literal_timezones_at_leading_middle_and_trailing_positions_are_never_overridden() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Case 1: Leading and middle explicit UTC/offset/IANA literals under default America/New_York,
    // plus a genuinely naive format with lowercase glue word ("at") that must still use America/New_York.
    let mut pos_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    pos_profile.timestamp = TimestampConfig {
        formats: vec![
            "%F UTC %T".to_string(),
            "+05:30 %F %T".to_string(),
            "%F +05:30 %T".to_string(),
            "-00:00 %F %T".to_string(),
            "Europe/Helsinki %F %T".to_string(),
            "%Y-%m-%d at %H:%M:%S".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let pos_csv_path = temp_dir.path().join("literal_positions.csv");
    fs::write(
        &pos_csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "MID-UTC,2026-01-01 UTC 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LEAD-OFF,+05:30 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "MID-OFF,2026-01-01 +05:30 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LEAD-NEG0,-00:00 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "LEAD-IANA,Europe/Helsinki 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "NAIVE-AT,2026-01-01 at 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write literal positions csv");

    let pos_preview = importer
        .preview(
            ImportInput::FilePath(&pos_csv_path),
            &pos_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("position literal preview should succeed");
    assert!(
        pos_preview.ready_to_import,
        "expected ready_to_import, got rows={:?} questions={:?}",
        pos_preview.rows, pos_preview.questions
    );
    assert_eq!(
        pos_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        pos_preview.candidate_fills[1].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        pos_preview.candidate_fills[2].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        pos_preview.candidate_fills[3].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        pos_preview.candidate_fills[4].timestamp_utc,
        "2026-01-01T08:00:00Z"
    );
    assert_eq!(
        pos_preview.candidate_fills[5].timestamp_utc,
        "2026-01-01T15:00:00Z"
    );

    // Case 2: Leading and middle ambiguous timezone abbreviations (`CST %F %T`, `%F AMT %T`)
    // under default America/New_York MUST prompt the user instead of applying America/New_York.
    let mut abbr_pos_profile =
        get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    abbr_pos_profile.timestamp = TimestampConfig {
        formats: vec!["CST %F %T".to_string(), "%F AMT %T".to_string()],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let abbr_pos_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "LEAD-CST,CST 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        "MID-AMT,2026-01-01 AMT 10:00:00,DEMO-A,SYN-IDX,sell,1,4201\n",
    );

    let abbr_pass1 = importer
        .preview(
            ImportInput::Bytes {
                label: "leading_middle_abbr.csv",
                bytes: abbr_pos_csv.as_bytes(),
            },
            &abbr_pos_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("pass 1 leading/middle abbreviation preview");
    assert!(!abbr_pass1.ready_to_import);
    assert_eq!(abbr_pass1.summary.new_executions, 0);
    assert_eq!(abbr_pass1.summary.invalid_rows, 0);
    assert_eq!(abbr_pass1.summary.needs_user_input_rows, 2);
    assert!(abbr_pass1.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::AmbiguousTimezoneAbbreviation {
            abbreviation,
            affected_line_numbers,
            ..
        } if abbreviation == "CST" && affected_line_numbers == &vec![2]
    )));
    assert!(abbr_pass1.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::AmbiguousTimezoneAbbreviation {
            abbreviation,
            affected_line_numbers,
            ..
        } if abbreviation == "AMT" && affected_line_numbers == &vec![3]
    )));

    let mut abbr_answers = BTreeMap::new();
    abbr_answers.insert("CST".to_string(), "America/Chicago".to_string());
    abbr_answers.insert("AMT".to_string(), "Asia/Yerevan".to_string());
    let abbr_pass2 = importer
        .preview(
            ImportInput::Bytes {
                label: "leading_middle_abbr.csv",
                bytes: abbr_pos_csv.as_bytes(),
            },
            &abbr_pos_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: abbr_answers,
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 leading/middle abbreviation preview");
    assert!(abbr_pass2.ready_to_import);
    assert_eq!(
        abbr_pass2.candidate_fills[0].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );
    assert_eq!(
        abbr_pass2.candidate_fills[1].timestamp_utc,
        "2026-01-01T06:00:00Z"
    );

    // Case 3: Contradictory explicit markers in one format (`+05:30 %F UTC %T`) must be rejected.
    let mut conflict_profile =
        get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    conflict_profile.timestamp = TimestampConfig {
        formats: vec!["+05:30 %F UTC %T".to_string()],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let conflict_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "CONF-1,+05:30 2026-01-01 UTC 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let conflict_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "conflicting_markers.csv",
                bytes: conflict_csv.as_bytes(),
            },
            &conflict_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("conflict preview");
    assert!(!conflict_preview.ready_to_import);
    assert_eq!(conflict_preview.summary.invalid_rows, 1);
    assert_eq!(conflict_preview.rows[0].line_number, 2);
}

#[test]
fn contract_invalid_utf8_bytes_report_affected_line_numbers_without_false_duplicates() {
    let profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    let mut raw_csv = Vec::new();
    raw_csv.extend_from_slice(b"fill_id,timestamp,account_id,contract,side,quantity,price\n");
    raw_csv.extend_from_slice(&[0x41, 0xFF]);
    raw_csv.extend_from_slice(b",2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100\n");
    raw_csv.extend_from_slice(&[0x41, 0xFE]);
    raw_csv.extend_from_slice(b",2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100\n");

    let preview = importer
        .preview(
            ImportInput::Bytes {
                label: "invalid_utf8.csv",
                bytes: &raw_csv,
            },
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview should report invalid UTF-8 rows cleanly");

    assert!(!preview.ready_to_import);
    assert_eq!(preview.summary.total_data_rows, 2);
    assert_eq!(preview.summary.invalid_rows, 2);
    assert_eq!(preview.summary.new_executions, 0);
    assert_eq!(preview.summary.duplicate_in_file_executions, 0);
    assert_eq!(preview.rows[0].line_number, 2);
    assert_eq!(preview.rows[0].status, PreviewRowStatus::Invalid);
    assert!(preview.rows[0].issues[0].message.contains("invalid UTF-8"));
    assert_eq!(preview.rows[1].line_number, 3);
    assert_eq!(preview.rows[1].status, PreviewRowStatus::Invalid);
    assert!(preview.rows[1].issues[0].message.contains("invalid UTF-8"));
}

#[test]
fn contract_shared_timezone_classifier_honors_prefixed_offsets_bracketed_labels_and_fails_closed() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Case 1: Prefixed offsets (`GMT+05:30`, `UTC+5:30`) and bracketed/punctuated labels (`(UTC):`, `[CST]:`)
    // under default America/New_York — both when embedded in the format AND when inline on a naive format.
    let mut profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    profile.timestamp = TimestampConfig {
        formats: vec![
            "GMT+05:30 %F %T".to_string(),
            "UTC+5:30 %F %T".to_string(),
            "[CST]: %F %T".to_string(),
            "(UTC): %F %T".to_string(),
            "%F %T".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };

    let csv_path = temp_dir.path().join("prefixed_and_bracketed_tz.csv");
    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "GMT-OFF,GMT+05:30 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "UTC-OFF,UTC+5:30 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "BRK-CST,[CST]: 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "PAR-UTC,(UTC): 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "INLINE-GMT,2026-01-01 10:00:00 GMT+05:30,DEMO-A,SYN-IDX,buy,1,4200\n",
            "INLINE-UTC,2026-01-01 10:00:00 UTC+5:30,DEMO-A,SYN-IDX,buy,1,4200\n",
            "INLINE-PAR,2026-01-01 10:00:00 (UTC):,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write prefixed/bracketed csv");

    let pass1 = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("pass 1 prefixed/bracketed preview");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.invalid_rows, 0);
    assert_eq!(pass1.summary.new_executions, 6);
    assert_eq!(pass1.summary.needs_user_input_rows, 1);
    assert!(pass1.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::AmbiguousTimezoneAbbreviation {
            abbreviation,
            affected_line_numbers,
            ..
        } if abbreviation == "CST" && affected_line_numbers == &vec![4]
    )));
    assert_eq!(
        pass1.rows[0].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        pass1.rows[1].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(pass1.rows[2].status, PreviewRowStatus::NeedsUserInput);
    assert_eq!(
        pass1.rows[3].executions[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );
    assert_eq!(
        pass1.rows[4].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        pass1.rows[5].executions[0].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        pass1.rows[6].executions[0].timestamp_utc,
        "2026-01-01T10:00:00Z"
    );

    let mut cst_answers = BTreeMap::new();
    cst_answers.insert("CST".to_string(), "America/Chicago".to_string());
    let pass2 = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: cst_answers,
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 CST resolved");
    assert!(pass2.ready_to_import);
    assert_eq!(
        pass2.rows[2].executions[0].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );

    // Case 2: Fail-closed rule — unrecognized/malformed timezone markers inside format literals
    // MUST reject the affected row with its line number and NEVER fall back to America/New_York.
    let mut fail_closed_profile =
        get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    fail_closed_profile.timestamp = TimestampConfig {
        formats: vec![
            "Mars/Olympus %F %T".to_string(),
            "GMT+99:00 %F %T".to_string(),
            "%F EST-5 %T".to_string(),
            "[bad-tz]: %F %T".to_string(),
            "%F %T UNKNOWNTZ".to_string(),
            "TZ=UTC %F %T".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let fail_closed_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "FC-1,Mars/Olympus 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        "FC-2,GMT+99:00 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        "FC-3,2026-01-01 EST-5 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        "FC-4,[bad-tz]: 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        "FC-5,2026-01-01 10:00:00 UNKNOWNTZ,DEMO-A,SYN-IDX,buy,1,4200\n",
        "FC-6,TZ=UTC 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let fc_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "fail_closed_tz.csv",
                bytes: fail_closed_csv.as_bytes(),
            },
            &fail_closed_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("fail-closed preview should report invalid rows cleanly");
    assert!(!fc_preview.ready_to_import);
    assert_eq!(fc_preview.summary.new_executions, 0);
    assert_eq!(fc_preview.summary.invalid_rows, 6);
    assert!(fc_preview.questions.is_empty());
    for (idx, expected_line) in (2_u64..=7).enumerate() {
        assert_eq!(fc_preview.rows[idx].line_number, expected_line);
        assert_eq!(fc_preview.rows[idx].status, PreviewRowStatus::Invalid);
    }
}

#[test]
fn contract_atomic_offset_units_and_prefixed_offset_specifiers_never_drop_sign_or_conflict() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();

    // Case 1: Spaced literal offsets (`- 0800`, `UTC - 0800`, `GMT + 05:30`, `[UTC - 0800]:`)
    // AND prefixed offset specifiers (`GMT%:z`, `UTC%z`, `[GMT%:z]:`, `UTC %z`) under default America/New_York.
    let mut profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    profile.timestamp = TimestampConfig {
        formats: vec![
            "%F %T - 0800".to_string(),
            "%F %T UTC - 0800".to_string(),
            "%F %T GMT%:z".to_string(),
            "%F %T UTC%z".to_string(),
            "[GMT%:z]: %F %T".to_string(),
            "%F %T [UTC - 0800]:".to_string(),
            "%F %T".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let csv_path = temp_dir.path().join("atomic_offsets_and_specifiers.csv");
    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price\n",
            "SP-NEG,2026-01-01 10:00:00 -0800,DEMO-A,SYN-IDX,buy,1,4200\n",
            "SP-UTC-NEG,2026-01-01 10:00:00 UTC-0800,DEMO-A,SYN-IDX,buy,1,4200\n",
            "SPEC-GMT,2026-01-01 10:00:00 GMT+05:30,DEMO-A,SYN-IDX,buy,1,4200\n",
            "SPEC-UTC,2026-01-01 10:00:00 UTC+0530,DEMO-A,SYN-IDX,buy,1,4200\n",
            "SPEC-BRK,[GMT+05:30]: 2026-01-01 10:00:00,DEMO-A,SYN-IDX,buy,1,4200\n",
            "BRK-SP,2026-01-01 10:00:00 [UTC - 0800]:,DEMO-A,SYN-IDX,buy,1,4200\n",
            "VAL-SP,2026-01-01 10:00:00 UTC - 0800,DEMO-A,SYN-IDX,buy,1,4200\n",
            "VAL-NEG,2026-01-01 10:00:00 - 0800,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write atomic offsets csv");

    let preview = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("atomic offset preview should succeed");
    assert!(
        preview.ready_to_import,
        "expected ready_to_import, got rows={:?} questions={:?}",
        preview.rows, preview.questions
    );
    assert_eq!(preview.summary.new_executions, 8);
    assert_eq!(
        preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );
    assert_eq!(
        preview.candidate_fills[1].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );
    assert_eq!(
        preview.candidate_fills[2].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        preview.candidate_fills[3].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        preview.candidate_fills[4].timestamp_utc,
        "2026-01-01T04:30:00Z"
    );
    assert_eq!(
        preview.candidate_fills[5].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );
    assert_eq!(
        preview.candidate_fills[6].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );
    assert_eq!(
        preview.candidate_fills[7].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );

    // Case 2: Incomplete, unsigned, or malformed split offsets MUST fail closed
    // (never fall back to America/New_York and never silently treat `UTC 0800` as UTC).
    let mut bad_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");
    bad_profile.timestamp = TimestampConfig {
        formats: vec![
            "%F %T UTC 0800".to_string(),
            "%F %T 0800".to_string(),
            "%F %T - 9999".to_string(),
            "%F %T UTC -".to_string(),
            "%F %T EST%z".to_string(),
            "%F %T %z UTC".to_string(),
        ],
        timezone: TimezoneConfig::Iana {
            timezone: "America/New_York".to_string(),
        },
    };
    let bad_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "BAD-1,2026-01-01 10:00:00 UTC 0800,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-2,2026-01-01 10:00:00 0800,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-3,2026-01-01 10:00:00 - 9999,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-4,2026-01-01 10:00:00 UTC -,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-5,2026-01-01 10:00:00 EST-0500,DEMO-A,SYN-IDX,buy,1,4200\n",
        "BAD-6,2026-01-01 10:00:00 +0530 UTC,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let bad_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "bad_atomic_offsets.csv",
                bytes: bad_csv.as_bytes(),
            },
            &bad_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("bad offset preview should report invalid rows");
    assert!(!bad_preview.ready_to_import);
    assert_eq!(bad_preview.summary.new_executions, 0);
    assert_eq!(bad_preview.summary.invalid_rows, 6);
    for (idx, expected_line) in (2_u64..=7).enumerate() {
        assert_eq!(bad_preview.rows[idx].line_number, expected_line);
        assert_eq!(bad_preview.rows[idx].status, PreviewRowStatus::Invalid);
    }
}

#[test]
fn contract_pm_before_timezone_unicode_tokens_and_conflicting_timezone_column_never_silently_corrupt(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();
    let iso_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");

    // 1. Built-in ISO mapping (24h, no %p): `2026-01-01 10:00:00 PM UTC` MUST be rejected
    // on line 2 rather than silently dropping PM and returning 10:00:00Z.
    // 2. Non-ASCII Unicode timezone token `ÅÅ` (4 UTF-8 bytes) MUST report invalid row on line 3
    // without panicking.
    // 3. Timestamp `2026-01-01 10:00:00-0800` with conflicting timezone column `+0530` MUST
    // be rejected on line 4 instead of ignoring the timezone column.
    // 4. Timestamp `2026-01-01T10:00:00Z` with conflicting timezone column `America/New_York`
    // MUST be rejected on line 5.
    // 5. Timestamp `2026-01-01 10:00:00-0800` with agreeing timezone column `-08:00` succeeds
    // on line 6 as `2026-01-01T18:00:00Z`.
    let csv_path = temp_dir.path().join("pm_unicode_and_tz_conflict.csv");
    fs::write(
        &csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "PM-DROP,2026-01-01 10:00:00 PM UTC,,DEMO-A,SYN-IDX,buy,1,4200\n",
            "UNI-TZ,2026-01-01 10:00:00 ÅÅ,,DEMO-A,SYN-IDX,buy,1,4200\n",
            "TZ-CONF,2026-01-01 10:00:00-0800,+0530,DEMO-A,SYN-IDX,buy,1,4200\n",
            "Z-CONF,2026-01-01T10:00:00Z,America/New_York,DEMO-A,SYN-IDX,buy,1,4200\n",
            "TZ-OK,2026-01-01 10:00:00-0800,-08:00,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write pm/unicode/conflict csv");

    let preview = importer
        .preview(
            ImportInput::FilePath(&csv_path),
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("preview should not panic and should report invalid rows cleanly");
    assert!(!preview.ready_to_import);
    assert_eq!(preview.summary.invalid_rows, 4);
    assert_eq!(preview.summary.new_executions, 1);

    assert_eq!(preview.rows[0].line_number, 2);
    assert_eq!(preview.rows[0].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[1].line_number, 3);
    assert_eq!(preview.rows[1].status, PreviewRowStatus::Invalid);
    assert_eq!(preview.rows[2].line_number, 4);
    assert_eq!(preview.rows[2].status, PreviewRowStatus::Invalid);
    assert!(preview.rows[2].issues[0].message.contains("conflicting"));
    assert_eq!(preview.rows[3].line_number, 5);
    assert_eq!(preview.rows[3].status, PreviewRowStatus::Invalid);
    assert!(preview.rows[3].issues[0].message.contains("conflicting"));
    assert_eq!(preview.rows[4].line_number, 6);
    assert_eq!(preview.rows[4].status, PreviewRowStatus::New);
    assert_eq!(
        preview.rows[4].executions[0].timestamp_utc,
        "2026-01-01T18:00:00Z"
    );

    // Also verify proper 12-hour format (`%I:%M:%S %p`) applies PM accurately to 22:00:00Z!
    let mut ampm_profile = iso_profile;
    ampm_profile.timestamp = TimestampConfig {
        formats: vec!["%Y-%m-%d %I:%M:%S %p".to_string()],
        timezone: TimezoneConfig::RequireExplicit,
    };
    let ampm_csv = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price\n",
        "PM-12H,2026-01-01 10:00:00 PM UTC,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let ampm_preview = importer
        .preview(
            ImportInput::Bytes {
                label: "pm_12h.csv",
                bytes: ampm_csv.as_bytes(),
            },
            &ampm_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("12-hour PM UTC preview");
    assert!(ampm_preview.ready_to_import);
    assert_eq!(
        ampm_preview.candidate_fills[0].timestamp_utc,
        "2026-01-01T22:00:00Z"
    );
}

#[test]
fn contract_sub_nanosecond_precision_is_rejected_and_ambiguous_tz_column_prompts_before_checking_conflict(
) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();
    let iso_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");

    // Case 1: Sub-nanosecond fractional seconds (>9 digits) must NOT be silently truncated
    // into false duplicates; both rows must be rejected with their exact line numbers.
    // Meanwhile, 9-digit nanosecond precision on line 4 remains valid.
    let frac_csv_path = temp_dir.path().join("sub_nanosecond_precision.csv");
    fs::write(
        &frac_csv_path,
        concat!(
            "timestamp,account_id,contract,side,quantity,price\n",
            "2026-01-01T10:00:00.1234567891Z,DEMO-A,SYN-IDX,buy,1,4200\n",
            "2026-01-01T10:00:00.1234567899Z,DEMO-A,SYN-IDX,buy,1,4200\n",
            "2026-01-01T10:00:00.123456789Z,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write sub-nanosecond csv");

    let frac_preview = importer
        .preview(
            ImportInput::FilePath(&frac_csv_path),
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("sub-nanosecond preview should report invalid rows cleanly");
    assert!(!frac_preview.ready_to_import);
    assert_eq!(frac_preview.summary.invalid_rows, 2);
    assert_eq!(frac_preview.summary.new_executions, 1);
    assert_eq!(frac_preview.summary.duplicate_in_file_executions, 0);
    assert_eq!(frac_preview.rows[0].line_number, 2);
    assert_eq!(frac_preview.rows[0].status, PreviewRowStatus::Invalid);
    assert!(frac_preview.rows[0].issues[0]
        .message
        .contains("nanosecond precision"));
    assert_eq!(frac_preview.rows[1].line_number, 3);
    assert_eq!(frac_preview.rows[1].status, PreviewRowStatus::Invalid);
    assert!(frac_preview.rows[1].issues[0]
        .message
        .contains("nanosecond precision"));
    assert_eq!(frac_preview.rows[2].line_number, 4);
    assert_eq!(frac_preview.rows[2].status, PreviewRowStatus::New);
    assert_eq!(
        frac_preview.rows[2].executions[0].timestamp_utc,
        "2026-01-01T10:00:00.123456789Z"
    );

    // Case 2: Explicit offset `-0600` alongside ambiguous timezone column `CST`
    // MUST ask the user to resolve CST first; accept `America/Chicago` (-06:00 on 2026-01-01)
    // and reject incompatible `Asia/Shanghai` (+08:00).
    let cst_csv_path = temp_dir.path().join("explicit_offset_with_cst_column.csv");
    fs::write(
        &cst_csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "CST-COL,2026-01-01 10:00:00-0600,CST,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write cst column csv");

    let pass1 = importer
        .preview(
            ImportInput::FilePath(&cst_csv_path),
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("pass 1 should ask for CST");
    assert!(!pass1.ready_to_import);
    assert_eq!(pass1.summary.invalid_rows, 0);
    assert_eq!(pass1.summary.needs_user_input_rows, 1);
    assert!(pass1.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::AmbiguousTimezoneAbbreviation {
            abbreviation,
            affected_line_numbers,
            ..
        } if abbreviation == "CST" && affected_line_numbers == &vec![2]
    )));

    // Compatible resolution: CST -> America/Chicago (-06:00 on 2026-01-01) agrees with -0600.
    let mut chicago = BTreeMap::new();
    chicago.insert("CST".to_string(), "America/Chicago".to_string());
    let pass2_ok = importer
        .preview(
            ImportInput::FilePath(&cst_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: chicago,
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 America/Chicago should succeed");
    assert!(pass2_ok.ready_to_import);
    assert_eq!(pass2_ok.summary.invalid_rows, 0);
    assert_eq!(pass2_ok.summary.new_executions, 1);
    assert_eq!(
        pass2_ok.candidate_fills[0].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );

    // Incompatible resolution: CST -> Asia/Shanghai (+08:00) conflicts with -0600.
    let mut shanghai = BTreeMap::new();
    shanghai.insert("CST".to_string(), "Asia/Shanghai".to_string());
    let pass2_conflict = importer
        .preview(
            ImportInput::FilePath(&cst_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: shanghai.clone(),
                ..Default::default()
            },
            &lookup,
        )
        .expect("pass 2 Asia/Shanghai should reject cleanly");
    assert!(!pass2_conflict.ready_to_import);
    assert_eq!(pass2_conflict.summary.invalid_rows, 1);
    assert_eq!(pass2_conflict.summary.new_executions, 0);
    assert_eq!(pass2_conflict.rows[0].line_number, 2);
    assert_eq!(pass2_conflict.rows[0].status, PreviewRowStatus::Invalid);
    assert!(pass2_conflict.rows[0].issues[0]
        .message
        .contains("conflicting"));

    // Case 3: Date-aware DST check — on 2026-07-01 America/Chicago is CDT (-05:00),
    // so resolving CST to America/Chicago alongside explicit -0600 must be rejected.
    let summer_csv = concat!(
        "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
        "CST-SUM,2026-07-01 10:00:00-0600,CST,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let mut chicago_summer = BTreeMap::new();
    chicago_summer.insert("CST".to_string(), "America/Chicago".to_string());
    let summer_res = importer
        .preview(
            ImportInput::Bytes {
                label: "summer_cst.csv",
                bytes: summer_csv.as_bytes(),
            },
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: chicago_summer.clone(),
                ..Default::default()
            },
            &lookup,
        )
        .expect("summer cst check");
    assert!(!summer_res.ready_to_import);
    assert_eq!(summer_res.summary.invalid_rows, 1);
    assert_eq!(summer_res.rows[0].line_number, 2);
    assert!(summer_res.rows[0].issues[0].message.contains("conflicting"));

    // Case 4: Symmetric inline CST + explicit -06:00 timezone column prompts first,
    // accepts America/Chicago, and rejects Asia/Shanghai.
    let sym_csv = concat!(
        "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
        "SYM-CST,2026-01-01 10:00:00 CST,-06:00,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let sym_pass1 = importer
        .preview(
            ImportInput::Bytes {
                label: "sym_cst.csv",
                bytes: sym_csv.as_bytes(),
            },
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("sym pass 1");
    assert_eq!(sym_pass1.summary.needs_user_input_rows, 1);
    assert_eq!(sym_pass1.questions.len(), 1);

    let sym_ok = importer
        .preview(
            ImportInput::Bytes {
                label: "sym_cst.csv",
                bytes: sym_csv.as_bytes(),
            },
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: chicago_summer,
                ..Default::default()
            },
            &lookup,
        )
        .expect("sym ok");
    assert!(sym_ok.ready_to_import);
    assert_eq!(
        sym_ok.candidate_fills[0].timestamp_utc,
        "2026-01-01T16:00:00Z"
    );

    let sym_bad = importer
        .preview(
            ImportInput::Bytes {
                label: "sym_cst.csv",
                bytes: sym_csv.as_bytes(),
            },
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: shanghai,
                ..Default::default()
            },
            &lookup,
        )
        .expect("sym bad");
    assert!(!sym_bad.ready_to_import);
    assert_eq!(sym_bad.summary.invalid_rows, 1);

    // Case 5: Sub-nanosecond fractional seconds in naive / space-separated timestamps
    // are also rejected with exact line numbers instead of truncated.
    let naive_frac_csv = concat!(
        "timestamp,account_id,contract,side,quantity,price\n",
        "2026-01-01 10:00:00.1234567891,DEMO-A,SYN-IDX,buy,1,4200\n",
        "2026-01-01 10:00:00.1234567899 UTC,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let naive_frac = importer
        .preview(
            ImportInput::Bytes {
                label: "naive_sub_ns.csv",
                bytes: naive_frac_csv.as_bytes(),
            },
            &iso_profile,
            &ImportPreviewOptions {
                timezone_override: Some("UTC".to_string()),
                ..Default::default()
            },
            &lookup,
        )
        .expect("naive sub-ns preview");
    assert!(!naive_frac.ready_to_import);
    assert_eq!(naive_frac.summary.invalid_rows, 2);
    assert_eq!(naive_frac.summary.duplicate_in_file_executions, 0);
    assert_eq!(naive_frac.rows[0].line_number, 2);
    assert_eq!(naive_frac.rows[1].line_number, 3);
}

#[test]
fn contract_compatible_timezones_reconcile_cleanly_across_dst_fold_and_gap_transitions() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let lookup = synthetic_lookup();
    let importer = CsvImporter::new();
    let iso_profile = get_builtin_csv_mapping("generic-executions-iso").expect("iso preset");

    // Case 1: Fall-back fold `2026-11-01 01:30:00 CST` with timezone column `America/Chicago`.
    // Resolving CST to `-06:00` pins 07:30:00Z, which agrees with America/Chicago's -06:00 fold
    // occurrence; resolving CST to `-05:00` pins 06:30:00Z; resolving CST to `US/Central` keeps
    // the DST fold question; resolving CST to `+08:00` or `Asia/Shanghai` rejects as conflicting.
    let fold_csv_path = temp_dir.path().join("dst_fold_cst_chicago.csv");
    fs::write(
        &fold_csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "FOLD-1,2026-11-01 01:30:00 CST,America/Chicago,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write fold csv");

    let pass1 = importer
        .preview(
            ImportInput::FilePath(&fold_csv_path),
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("pass 1 should ask for CST");
    assert_eq!(pass1.summary.invalid_rows, 0);
    assert_eq!(pass1.summary.needs_user_input_rows, 1);
    assert!(pass1.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::AmbiguousTimezoneAbbreviation { abbreviation, .. } if abbreviation == "CST"
    )));

    let mut fixed_minus6 = BTreeMap::new();
    fixed_minus6.insert("CST".to_string(), "-06:00".to_string());
    let fold_minus6 = importer
        .preview(
            ImportInput::FilePath(&fold_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: fixed_minus6,
                ..Default::default()
            },
            &lookup,
        )
        .expect("CST -> -06:00 with America/Chicago should resolve");
    assert!(fold_minus6.ready_to_import);
    assert_eq!(fold_minus6.summary.invalid_rows, 0);
    assert_eq!(
        fold_minus6.candidate_fills[0].timestamp_utc,
        "2026-11-01T07:30:00Z"
    );

    let mut fixed_minus5 = BTreeMap::new();
    fixed_minus5.insert("CST".to_string(), "-05:00".to_string());
    let fold_minus5 = importer
        .preview(
            ImportInput::FilePath(&fold_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: fixed_minus5,
                ..Default::default()
            },
            &lookup,
        )
        .expect("CST -> -05:00 with America/Chicago should resolve");
    assert!(fold_minus5.ready_to_import);
    assert_eq!(
        fold_minus5.candidate_fills[0].timestamp_utc,
        "2026-11-01T06:30:00Z"
    );

    let mut us_central = BTreeMap::new();
    us_central.insert("CST".to_string(), "US/Central".to_string());
    let fold_alias_q = importer
        .preview(
            ImportInput::FilePath(&fold_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: us_central.clone(),
                ..Default::default()
            },
            &lookup,
        )
        .expect("CST -> US/Central with America/Chicago should ask DST fold");
    assert!(!fold_alias_q.ready_to_import);
    assert_eq!(fold_alias_q.summary.invalid_rows, 0);
    assert_eq!(fold_alias_q.summary.needs_user_input_rows, 1);
    assert!(fold_alias_q.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::AmbiguousDstTransition {
            question_id,
            line_number: 2,
            ..
        } if question_id == "dst-fold:line-2:timestamp"
    )));

    let mut dst_later = BTreeMap::new();
    dst_later.insert(
        "dst-fold:line-2:timestamp".to_string(),
        DstResolutionChoice::Later,
    );
    let fold_alias_resolved = importer
        .preview(
            ImportInput::FilePath(&fold_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: us_central,
                dst_resolutions: dst_later,
                ..Default::default()
            },
            &lookup,
        )
        .expect("CST -> US/Central with DST Later should resolve");
    assert!(fold_alias_resolved.ready_to_import);
    assert_eq!(
        fold_alias_resolved.candidate_fills[0].timestamp_utc,
        "2026-11-01T07:30:00Z"
    );

    let mut conflict_shanghai = BTreeMap::new();
    conflict_shanghai.insert("CST".to_string(), "Asia/Shanghai".to_string());
    let fold_conflict = importer
        .preview(
            ImportInput::FilePath(&fold_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                abbreviation_resolutions: conflict_shanghai,
                ..Default::default()
            },
            &lookup,
        )
        .expect("CST -> Asia/Shanghai with America/Chicago should reject");
    assert!(!fold_conflict.ready_to_import);
    assert_eq!(fold_conflict.summary.invalid_rows, 1);
    assert_eq!(fold_conflict.rows[0].line_number, 2);

    // Case 2: Spring-forward gap `2026-03-08 02:30:00 America/Chicago` with timezone column
    // `US/Central` MUST ask for DST gap resolution, not report a conflict.
    let gap_csv_path = temp_dir.path().join("dst_gap_chicago_us_central.csv");
    fs::write(
        &gap_csv_path,
        concat!(
            "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
            "GAP-1,2026-03-08 02:30:00 America/Chicago,US/Central,DEMO-A,SYN-IDX,buy,1,4200\n",
        ),
    )
    .expect("write gap csv");

    let gap_pass1 = importer
        .preview(
            ImportInput::FilePath(&gap_csv_path),
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("gap pass 1 should prompt");
    assert!(!gap_pass1.ready_to_import);
    assert_eq!(gap_pass1.summary.invalid_rows, 0);
    assert_eq!(gap_pass1.summary.needs_user_input_rows, 1);
    assert!(gap_pass1.questions.iter().any(|q| matches!(
        q,
        ImportQuestion::NonExistentDstTransition {
            question_id,
            line_number: 2,
            ..
        } if question_id == "dst-gap:line-2:timestamp"
    )));

    let mut dst_pre = BTreeMap::new();
    dst_pre.insert(
        "dst-gap:line-2:timestamp".to_string(),
        DstResolutionChoice::PreTransitionOffset,
    );
    let gap_pass2 = importer
        .preview(
            ImportInput::FilePath(&gap_csv_path),
            &iso_profile,
            &ImportPreviewOptions {
                dst_resolutions: dst_pre,
                ..Default::default()
            },
            &lookup,
        )
        .expect("gap pass 2 should resolve");
    assert!(gap_pass2.ready_to_import);
    assert_eq!(
        gap_pass2.candidate_fills[0].timestamp_utc,
        "2026-03-08T08:30:00Z"
    );

    // Case 3: Genuine conflicts across different zones during DST transitions are still rejected.
    let genuine_conflict_csv = concat!(
        "fill_id,timestamp,timezone,account_id,contract,side,quantity,price\n",
        "CONF-GAP,2026-03-08 02:30:00 America/New_York,America/Chicago,DEMO-A,SYN-IDX,buy,1,4200\n",
        "CONF-FOLD,2026-11-01 01:30:00 America/New_York,America/Chicago,DEMO-A,SYN-IDX,buy,1,4200\n",
    );
    let genuine_conflict = importer
        .preview(
            ImportInput::Bytes {
                label: "dst_genuine_conflicts.csv",
                bytes: genuine_conflict_csv.as_bytes(),
            },
            &iso_profile,
            &ImportPreviewOptions::default(),
            &lookup,
        )
        .expect("genuine DST conflicts should reject");
    assert!(!genuine_conflict.ready_to_import);
    assert_eq!(genuine_conflict.summary.invalid_rows, 2);
    assert_eq!(genuine_conflict.rows[0].line_number, 2);
    assert_eq!(genuine_conflict.rows[1].line_number, 3);
}

#[test]
fn inspect_csv_source_handles_bom_delimiters_duplicates_headerless_and_limits() {
    // 1. UTF-8 BOM + preamble skip + comment row + duplicate header detection.
    let mut csv_with_bom = Vec::from([0xEF_u8, 0xBB, 0xBF]);
    csv_with_bom.extend_from_slice(
        concat!(
            "Synthetic Export Report\n",
            "# comment before header\n",
            "fill_id,timestamp,Price,price,quantity\n",
            "\n",
            "F-1,2026-01-05T14:30:00Z,4200.25,4200.25,2\n",
            "F-2,2026-01-05T14:35:00Z,4204.50,4204.50,2\n",
        )
        .as_bytes(),
    );

    let inspected = inspect_csv_source(
        ImportInput::Bytes {
            label: "bom_dup.csv",
            bytes: &csv_with_bom,
        },
        &CsvInspectOptions {
            csv: CsvFormatConfig {
                skip_rows: 1,
                comment_prefix: Some("#".to_string()),
                ..Default::default()
            },
            max_sample_rows: Some(2),
            max_file_bytes: None,
        },
    )
    .expect("inspect bom csv");
    assert_eq!(inspected.header_line_number, Some(3));
    assert_eq!(inspected.column_count, 5);
    assert_eq!(inspected.duplicate_headers, vec!["Price"]);
    assert_eq!(inspected.sample_rows.len(), 2);
    assert_eq!(inspected.sample_rows[0].line_number, 5);
    assert_eq!(inspected.sample_rows[1].line_number, 6);
    assert_eq!(inspected.detected_delimiter_hint, None);

    // 2. Semicolon-delimited CSV inspected with default comma delimiter surfaces ';' hint.
    let eu_csv =
        "exec_id;timestamp;contract;side;qty;price\nE1;05.01.2026 14:30:00;SYN-IDX;buy;1;4200,50\n";
    let hinted = inspect_csv_source(
        ImportInput::Bytes {
            label: "eu.csv",
            bytes: eu_csv.as_bytes(),
        },
        &CsvInspectOptions::default(),
    )
    .expect("inspect eu csv with comma");
    assert_eq!(hinted.column_count, 1);
    assert_eq!(hinted.detected_delimiter_hint.as_deref(), Some(";"));

    // 3. Headerless CSV returns empty headers and line 1 sample rows.
    let headerless = "2026-01-05T14:30:00Z,SYN-IDX,buy,2,4200.25\n";
    let no_hdr = inspect_csv_source(
        ImportInput::Bytes {
            label: "headerless.csv",
            bytes: headerless.as_bytes(),
        },
        &CsvInspectOptions {
            csv: CsvFormatConfig {
                has_header: false,
                ..Default::default()
            },
            max_sample_rows: Some(3),
            max_file_bytes: None,
        },
    )
    .expect("inspect headerless");
    assert!(!no_hdr.has_header);
    assert!(no_hdr.headers.is_empty());
    assert_eq!(no_hdr.column_count, 5);
    assert_eq!(no_hdr.sample_rows[0].line_number, 1);

    // 4. Rejects empty input, invalid maxSampleRows, and oversized input.
    assert!(matches!(
        inspect_csv_source(
            ImportInput::Bytes {
                label: "empty.csv",
                bytes: b"",
            },
            &CsvInspectOptions::default(),
        ),
        Err(ImportError::EmptyInput)
    ));
    assert!(matches!(
        inspect_csv_source(
            ImportInput::Bytes {
                label: "bad_limit.csv",
                bytes: headerless.as_bytes(),
            },
            &CsvInspectOptions {
                max_sample_rows: Some(0),
                ..Default::default()
            },
        ),
        Err(ImportError::InvalidOption {
            field: "maxSampleRows",
            ..
        })
    ));
    assert!(matches!(
        inspect_csv_source(
            ImportInput::Bytes {
                label: "too_large.csv",
                bytes: headerless.as_bytes(),
            },
            &CsvInspectOptions {
                max_file_bytes: Some(8),
                ..Default::default()
            },
        ),
        Err(ImportError::FileTooLarge { .. })
    ));
}
