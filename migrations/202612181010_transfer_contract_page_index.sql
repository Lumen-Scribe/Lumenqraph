-- Match the contract-scoped transfer endpoint's newest-first keyset page.
CREATE INDEX IF NOT EXISTS idx_transfers_contract_ledger_event
    ON token_transfers (contract_id, ledger DESC, event_id DESC);
