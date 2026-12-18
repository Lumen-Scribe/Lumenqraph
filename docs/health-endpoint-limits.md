# Health endpoint request limits

Health probes are public and currently query Postgres on each request. Deployments should apply edge rate limits until an application-side health cache and explicit probe limiter are implemented.
