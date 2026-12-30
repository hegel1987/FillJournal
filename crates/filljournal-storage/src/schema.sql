-- FillJournal reduced local SQLite schema (v1).
-- All monetary, price, quantity, multiplier, tick-size, risk, and R-multiple
-- values are stored as exact base-10 DECIMAL strings in TEXT columns, never REAL.

CREATE TABLE schema_migrations (
    version INTEGER PRIMARY KEY NOT NULL CHECK (version > 0),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    checksum TEXT NOT NULL CHECK (length(trim(checksum)) > 0),
    applied_at_utc TEXT NOT NULL CHECK (length(trim(applied_at_utc)) > 0)
) STRICT;

CREATE TABLE accounts (
    account_id TEXT PRIMARY KEY NOT NULL CHECK (
        length(trim(account_id)) > 0 AND account_id = trim(account_id)
    ),
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
    account_kind TEXT NOT NULL CHECK (
        account_kind IN ('live', 'sim', 'demo', 'paper', 'other')
    ),
    base_currency TEXT NOT NULL CHECK (
        length(base_currency) > 0
        AND base_currency = upper(base_currency)
        AND instr(base_currency, ' ') = 0
    ),
    broker TEXT CHECK (broker IS NULL OR length(trim(broker)) > 0),
    is_archived INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1)),
    notes TEXT,
    created_at_utc TEXT NOT NULL CHECK (length(trim(created_at_utc)) > 0),
    updated_at_utc TEXT NOT NULL CHECK (length(trim(updated_at_utc)) > 0)
) STRICT;

CREATE TABLE instruments (
    symbol TEXT PRIMARY KEY NOT NULL CHECK (
        length(trim(symbol)) > 0 AND symbol = trim(symbol)
    ),
    root_symbol TEXT NOT NULL CHECK (
        length(trim(root_symbol)) > 0 AND root_symbol = trim(root_symbol)
    ),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    asset_class TEXT NOT NULL CHECK (
        asset_class IN ('future', 'equity', 'commodity', 'fx', 'option', 'crypto', 'other')
    ),
    currency TEXT NOT NULL CHECK (
        length(currency) > 0
        AND currency = upper(currency)
        AND instr(currency, ' ') = 0
    ),
    multiplier TEXT NOT NULL CHECK (length(trim(multiplier)) > 0),
    tick_size TEXT CHECK (tick_size IS NULL OR length(trim(tick_size)) > 0),
    created_at_utc TEXT NOT NULL CHECK (length(trim(created_at_utc)) > 0),
    updated_at_utc TEXT NOT NULL CHECK (length(trim(updated_at_utc)) > 0)
) STRICT;

CREATE TABLE fills (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE RESTRICT,
    contract TEXT NOT NULL REFERENCES instruments(symbol) ON DELETE RESTRICT,
    fill_id TEXT NOT NULL CHECK (
        length(trim(fill_id)) > 0 AND fill_id = trim(fill_id)
    ),
    order_id TEXT CHECK (order_id IS NULL OR length(trim(order_id)) > 0),
    sequence INTEGER CHECK (
        sequence IS NULL OR (sequence >= 0 AND sequence <= 9007199254740991)
    ),
    timestamp_utc TEXT NOT NULL CHECK (length(trim(timestamp_utc)) > 0),
    timestamp_secs INTEGER NOT NULL,
    timestamp_subsec_nanos INTEGER NOT NULL CHECK (
        timestamp_subsec_nanos >= 0 AND timestamp_subsec_nanos < 1000000000
    ),
    side TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
    quantity TEXT NOT NULL CHECK (length(trim(quantity)) > 0),
    price TEXT NOT NULL CHECK (length(trim(price)) > 0),
    commission TEXT CHECK (commission IS NULL OR length(trim(commission)) > 0),
    fee TEXT CHECK (fee IS NULL OR length(trim(fee)) > 0),
    created_at_utc TEXT NOT NULL CHECK (length(trim(created_at_utc)) > 0),
    UNIQUE (account_id, contract, fill_id)
) STRICT;

CREATE INDEX idx_fills_account_contract_order
    ON fills (account_id, contract, timestamp_secs, timestamp_subsec_nanos, sequence, fill_id);

CREATE TABLE trade_risks (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE RESTRICT,
    contract TEXT NOT NULL REFERENCES instruments(symbol) ON DELETE RESTRICT,
    opening_fill_id TEXT NOT NULL CHECK (
        length(trim(opening_fill_id)) > 0 AND opening_fill_id = trim(opening_fill_id)
    ),
    opening_side TEXT NOT NULL CHECK (opening_side IN ('long', 'short')),
    opening_role TEXT NOT NULL CHECK (opening_role IN ('open', 'reversalOpen')),
    opening_quantity TEXT NOT NULL CHECK (length(trim(opening_quantity)) > 0),
    trade_id TEXT CHECK (trade_id IS NULL OR length(trim(trade_id)) > 0),
    currency TEXT NOT NULL CHECK (
        length(currency) > 0
        AND currency = upper(currency)
        AND instr(currency, ' ') = 0
    ),
    initial_risk TEXT CHECK (initial_risk IS NULL OR length(trim(initial_risk)) > 0),
    updated_at_utc TEXT NOT NULL CHECK (length(trim(updated_at_utc)) > 0),
    PRIMARY KEY (account_id, contract, opening_fill_id),
    FOREIGN KEY (account_id, contract, opening_fill_id)
        REFERENCES fills(account_id, contract, fill_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX idx_trade_risks_account ON trade_risks (account_id);
CREATE UNIQUE INDEX idx_trade_risks_active_trade_id
    ON trade_risks (trade_id) WHERE trade_id IS NOT NULL;

-- Derived tables below are rebuilt exclusively from stored fills, instruments,
-- and trade_risks using the filljournal-calc crate.

CREATE TABLE trades (
    trade_id TEXT PRIMARY KEY NOT NULL CHECK (length(trim(trade_id)) > 0),
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE RESTRICT,
    contract TEXT NOT NULL REFERENCES instruments(symbol) ON DELETE RESTRICT,
    instrument TEXT NOT NULL CHECK (length(trim(instrument)) > 0),
    currency TEXT NOT NULL CHECK (
        length(currency) > 0
        AND currency = upper(currency)
        AND instr(currency, ' ') = 0
    ),
    contract_multiplier TEXT NOT NULL CHECK (length(trim(contract_multiplier)) > 0),
    side TEXT NOT NULL CHECK (side IN ('long', 'short')),
    status TEXT NOT NULL CHECK (status IN ('open', 'closed')),
    opened_at_utc TEXT NOT NULL CHECK (length(trim(opened_at_utc)) > 0),
    opened_at_secs INTEGER NOT NULL,
    opened_at_subsec_nanos INTEGER NOT NULL CHECK (
        opened_at_subsec_nanos >= 0 AND opened_at_subsec_nanos < 1000000000
    ),
    opening_sequence INTEGER CHECK (
        opening_sequence IS NULL OR (opening_sequence >= 0 AND opening_sequence <= 9007199254740991)
    ),
    opening_fill_id TEXT NOT NULL CHECK (length(trim(opening_fill_id)) > 0),
    closed_at_utc TEXT CHECK (closed_at_utc IS NULL OR length(trim(closed_at_utc)) > 0),
    entry_quantity TEXT NOT NULL CHECK (length(trim(entry_quantity)) > 0),
    exit_quantity TEXT NOT NULL CHECK (length(trim(exit_quantity)) > 0),
    open_quantity TEXT NOT NULL CHECK (length(trim(open_quantity)) > 0),
    max_quantity TEXT NOT NULL CHECK (length(trim(max_quantity)) > 0),
    average_entry_price TEXT NOT NULL CHECK (length(trim(average_entry_price)) > 0),
    open_average_entry_price TEXT CHECK (
        open_average_entry_price IS NULL OR length(trim(open_average_entry_price)) > 0
    ),
    average_exit_price TEXT CHECK (
        average_exit_price IS NULL OR length(trim(average_exit_price)) > 0
    ),
    entry_notional TEXT NOT NULL CHECK (length(trim(entry_notional)) > 0),
    exit_notional TEXT NOT NULL CHECK (length(trim(exit_notional)) > 0),
    realized_gross_pnl TEXT NOT NULL CHECK (length(trim(realized_gross_pnl)) > 0),
    realized_commission_state TEXT NOT NULL CHECK (realized_commission_state IN ('known', 'unknown')),
    realized_commission TEXT,
    realized_fee_state TEXT NOT NULL CHECK (realized_fee_state IN ('known', 'unknown')),
    realized_fee TEXT,
    realized_cost_state TEXT NOT NULL CHECK (realized_cost_state IN ('known', 'unknown')),
    realized_cost TEXT,
    realized_net_pnl_state TEXT NOT NULL CHECK (realized_net_pnl_state IN ('known', 'unknown')),
    realized_net_pnl TEXT,
    open_commission_state TEXT NOT NULL CHECK (open_commission_state IN ('known', 'unknown')),
    open_commission TEXT,
    open_fee_state TEXT NOT NULL CHECK (open_fee_state IN ('known', 'unknown')),
    open_fee TEXT,
    open_cost_state TEXT NOT NULL CHECK (open_cost_state IN ('known', 'unknown')),
    open_cost TEXT,
    initial_risk TEXT CHECK (initial_risk IS NULL OR length(trim(initial_risk)) > 0),
    r_multiple_state TEXT NOT NULL CHECK (
        r_multiple_state IN ('calculated', 'notCalculable', 'unknown')
    ),
    r_multiple TEXT,
    has_missing_fee INTEGER NOT NULL CHECK (has_missing_fee IN (0, 1)),
    has_missing_cost INTEGER NOT NULL CHECK (has_missing_cost IN (0, 1)),
    CHECK (
        (realized_commission_state = 'known' AND realized_commission IS NOT NULL)
        OR (realized_commission_state = 'unknown' AND realized_commission IS NULL)
    ),
    CHECK (
        (realized_fee_state = 'known' AND realized_fee IS NOT NULL)
        OR (realized_fee_state = 'unknown' AND realized_fee IS NULL)
    ),
    CHECK (
        (realized_cost_state = 'known' AND realized_cost IS NOT NULL)
        OR (realized_cost_state = 'unknown' AND realized_cost IS NULL)
    ),
    CHECK (
        (realized_net_pnl_state = 'known' AND realized_net_pnl IS NOT NULL)
        OR (realized_net_pnl_state = 'unknown' AND realized_net_pnl IS NULL)
    ),
    CHECK (
        (open_commission_state = 'known' AND open_commission IS NOT NULL)
        OR (open_commission_state = 'unknown' AND open_commission IS NULL)
    ),
    CHECK (
        (open_fee_state = 'known' AND open_fee IS NOT NULL)
        OR (open_fee_state = 'unknown' AND open_fee IS NULL)
    ),
    CHECK (
        (open_cost_state = 'known' AND open_cost IS NOT NULL)
        OR (open_cost_state = 'unknown' AND open_cost IS NULL)
    ),
    CHECK (
        (r_multiple_state = 'calculated' AND r_multiple IS NOT NULL)
        OR (r_multiple_state != 'calculated' AND r_multiple IS NULL)
    )
) STRICT;

CREATE INDEX idx_trades_order
    ON trades (opened_at_secs, opened_at_subsec_nanos, account_id, contract, opening_sequence, opening_fill_id);

CREATE INDEX idx_trades_account
    ON trades (account_id, opened_at_secs, opened_at_subsec_nanos);

CREATE TABLE trade_legs (
    trade_id TEXT NOT NULL REFERENCES trades(trade_id) ON DELETE CASCADE,
    leg_index INTEGER NOT NULL CHECK (leg_index >= 0),
    account_id TEXT NOT NULL,
    contract TEXT NOT NULL,
    fill_id TEXT NOT NULL,
    order_id TEXT CHECK (order_id IS NULL OR length(trim(order_id)) > 0),
    sequence INTEGER CHECK (
        sequence IS NULL OR (sequence >= 0 AND sequence <= 9007199254740991)
    ),
    timestamp_utc TEXT NOT NULL CHECK (length(trim(timestamp_utc)) > 0),
    side TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
    role TEXT NOT NULL CHECK (
        role IN ('open', 'add', 'partialClose', 'close', 'reversalClose', 'reversalOpen')
    ),
    quantity TEXT NOT NULL CHECK (length(trim(quantity)) > 0),
    fill_quantity TEXT NOT NULL CHECK (length(trim(fill_quantity)) > 0),
    price TEXT NOT NULL CHECK (length(trim(price)) > 0),
    notional_value TEXT NOT NULL CHECK (length(trim(notional_value)) > 0),
    matched_entry_price TEXT CHECK (
        matched_entry_price IS NULL OR length(trim(matched_entry_price)) > 0
    ),
    position_quantity_after TEXT NOT NULL CHECK (length(trim(position_quantity_after)) > 0),
    position_average_entry_price_after TEXT CHECK (
        position_average_entry_price_after IS NULL
        OR length(trim(position_average_entry_price_after)) > 0
    ),
    commission TEXT CHECK (commission IS NULL OR length(trim(commission)) > 0),
    fee TEXT CHECK (fee IS NULL OR length(trim(fee)) > 0),
    allocated_commission_state TEXT NOT NULL CHECK (
        allocated_commission_state IN ('known', 'unknown')
    ),
    allocated_commission TEXT,
    allocated_fee_state TEXT NOT NULL CHECK (allocated_fee_state IN ('known', 'unknown')),
    allocated_fee TEXT,
    allocated_cost_state TEXT NOT NULL CHECK (allocated_cost_state IN ('known', 'unknown')),
    allocated_cost TEXT,
    matched_entry_cost_state TEXT CHECK (
        matched_entry_cost_state IS NULL
        OR matched_entry_cost_state IN ('known', 'unknown')
    ),
    matched_entry_cost TEXT,
    realized_gross_pnl TEXT CHECK (
        realized_gross_pnl IS NULL OR length(trim(realized_gross_pnl)) > 0
    ),
    realized_cost_state TEXT CHECK (
        realized_cost_state IS NULL OR realized_cost_state IN ('known', 'unknown')
    ),
    realized_cost TEXT,
    realized_net_pnl_state TEXT CHECK (
        realized_net_pnl_state IS NULL OR realized_net_pnl_state IN ('known', 'unknown')
    ),
    realized_net_pnl TEXT,
    PRIMARY KEY (trade_id, leg_index),
    FOREIGN KEY (account_id, contract, fill_id)
        REFERENCES fills(account_id, contract, fill_id) ON DELETE CASCADE,
    CHECK (
        (allocated_commission_state = 'known' AND allocated_commission IS NOT NULL)
        OR (allocated_commission_state = 'unknown' AND allocated_commission IS NULL)
    ),
    CHECK (
        (allocated_fee_state = 'known' AND allocated_fee IS NOT NULL)
        OR (allocated_fee_state = 'unknown' AND allocated_fee IS NULL)
    ),
    CHECK (
        (allocated_cost_state = 'known' AND allocated_cost IS NOT NULL)
        OR (allocated_cost_state = 'unknown' AND allocated_cost IS NULL)
    ),
    CHECK (
        matched_entry_cost_state IS NULL
        OR (matched_entry_cost_state = 'known' AND matched_entry_cost IS NOT NULL)
        OR (matched_entry_cost_state = 'unknown' AND matched_entry_cost IS NULL)
    ),
    CHECK (
        realized_cost_state IS NULL
        OR (realized_cost_state = 'known' AND realized_cost IS NOT NULL)
        OR (realized_cost_state = 'unknown' AND realized_cost IS NULL)
    ),
    CHECK (
        realized_net_pnl_state IS NULL
        OR (realized_net_pnl_state = 'known' AND realized_net_pnl IS NOT NULL)
        OR (realized_net_pnl_state = 'unknown' AND realized_net_pnl IS NULL)
    )
) STRICT;

CREATE TABLE positions (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE RESTRICT,
    contract TEXT NOT NULL REFERENCES instruments(symbol) ON DELETE RESTRICT,
    instrument TEXT NOT NULL CHECK (length(trim(instrument)) > 0),
    currency TEXT NOT NULL CHECK (
        length(currency) > 0
        AND currency = upper(currency)
        AND instr(currency, ' ') = 0
    ),
    contract_multiplier TEXT NOT NULL CHECK (length(trim(contract_multiplier)) > 0),
    trade_id TEXT NOT NULL REFERENCES trades(trade_id) ON DELETE CASCADE,
    side TEXT NOT NULL CHECK (side IN ('long', 'short')),
    quantity TEXT NOT NULL CHECK (length(trim(quantity)) > 0),
    average_entry_price TEXT NOT NULL CHECK (length(trim(average_entry_price)) > 0),
    notional_value TEXT NOT NULL CHECK (length(trim(notional_value)) > 0),
    open_commission_state TEXT NOT NULL CHECK (open_commission_state IN ('known', 'unknown')),
    open_commission TEXT,
    open_fee_state TEXT NOT NULL CHECK (open_fee_state IN ('known', 'unknown')),
    open_fee TEXT,
    open_cost_state TEXT NOT NULL CHECK (open_cost_state IN ('known', 'unknown')),
    open_cost TEXT,
    opened_at_utc TEXT NOT NULL CHECK (length(trim(opened_at_utc)) > 0),
    last_fill_at_utc TEXT NOT NULL CHECK (length(trim(last_fill_at_utc)) > 0),
    has_missing_fee INTEGER NOT NULL CHECK (has_missing_fee IN (0, 1)),
    has_missing_cost INTEGER NOT NULL CHECK (has_missing_cost IN (0, 1)),
    PRIMARY KEY (account_id, contract),
    CHECK (
        (open_commission_state = 'known' AND open_commission IS NOT NULL)
        OR (open_commission_state = 'unknown' AND open_commission IS NULL)
    ),
    CHECK (
        (open_fee_state = 'known' AND open_fee IS NOT NULL)
        OR (open_fee_state = 'unknown' AND open_fee IS NULL)
    ),
    CHECK (
        (open_cost_state = 'known' AND open_cost IS NOT NULL)
        OR (open_cost_state = 'unknown' AND open_cost IS NULL)
    )
) STRICT;
