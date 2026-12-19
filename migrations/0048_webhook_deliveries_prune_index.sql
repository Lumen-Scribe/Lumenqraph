CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_deliveries_prune
    ON webhook_deliveries (created_at)
    WHERE status IN ('delivered','failed');
