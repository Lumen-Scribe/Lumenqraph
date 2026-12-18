-- Keep invalid persisted limits from disabling per-key throttling.
UPDATE api_keys SET rate_limit_per_min = 1 WHERE rate_limit_per_min <= 0;
ALTER TABLE api_keys
    ADD CONSTRAINT api_keys_rate_limit_positive CHECK (rate_limit_per_min > 0) NOT VALID;
ALTER TABLE api_keys VALIDATE CONSTRAINT api_keys_rate_limit_positive;
