-- Remove write-amplifying GIN indexes that have no matching containment queries.
DROP INDEX IF EXISTS idx_contract_state_storage;
DROP INDEX IF EXISTS idx_contract_data_value;

