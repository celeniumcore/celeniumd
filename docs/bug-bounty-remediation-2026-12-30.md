# Bug bounty remediation — 2026-12-30

Source report: `~/.hermes/profiles/devops/cache/scratch/bugbounty-hermes-main/report.md`
(owner-authorized review of Celenium assets only; no third-party targets, no destructive
transactions, no credential use).

## CEL-01 — Medium — internal metrics/backend exposed on public :3031 — FIXED

Root cause: bridge backend listened on `0.0.0.0:3031`; UFW allowed TCP 3031; nginx also
proxied `/bridge/` to the backend, so `/bridge/metrics` stayed reachable through HTTPS even
when the direct port was closed. Exposed metrics included worker IP/wallet labels.

Changes applied on 2026-12-30 (UTC):
- `/etc/celenium-bridge-mainnet/config.yaml`: `web_dashboard_port` → `127.0.0.1:3031`,
  `prom_port` → `127.0.0.1:2115` (backup `.bak-20261230-013738`).
- UFW: deleted public allow rules for `3031/tcp` and `2115/tcp` (IPv4 + IPv6).
- `/etc/nginx/sites-enabled/celenium.web.id`: added deny block
  `location ~ ^/bridge/metrics(/|$) { return 404; }`; reloaded nginx.
- Local failover source files (`~/celenium-failover/failover.sh` and
  `vps/celenium-bridge-mainnet/config.yaml`) now use loopback binds/forwards
  (`127.0.0.1:3031` / `127.0.0.1:2115`) so a future failover cannot re-expose them.
- Restarted `celenium-bridge-mainnet`; service active.

Verification:
- VPS listeners: `127.0.0.1:3031`, `127.0.0.1:2115`, `0.0.0.0:5556` (stratum remains public).
- `curl http://celenium.web.id:3031/metrics` → timeout/blocked.
- `curl https://celenium.web.id/bridge/metrics` → HTTP 404.
- `https://celenium.web.id/api/status` → 200, `web_bind: 127.0.0.1:3031`.
- Public site/api/faucet 200; bridge log: `connected|synced`, 4 workers, ~192 MH/s.

Residual: internal Prometheus payload still contains raw worker IP labels, but is now
loopback-only (not reachable through :3031 or nginx). Hashing/removing the label is a later
privacy hardening if metrics are ever exported again.

## CEL-02 — Low — faucet daily cap showed 0 — code hardening + root-cause correction

Observed at 2026-12-30 ~01:31 UTC: `dailyCapPradha=0`, `freeFundsPradha=63423`,
`matureReservoirPradha=251526819`, `outstandingPradha=1463396`; configured operational
buffer is `250000000` and minimum reward is `100000`, so free cash was below the minimum
reward (underfunded/held by buffer), not only a midnight rollover problem.

After the bridge restart the fresh snapshot reported `matureReservoirPradha=291038620`,
`freeFundsPradha=39575224`, `dailyCapPradha=8381611` (verified live); faucet cap is positive
again without changing funds or ledger.

Latent code bug fixed in `bridge/src/faucet.rs` + `bridge/src/prom.rs`:
- `FaucetState::funding_needs_refresh_at(now)` treats a UTC-day mismatch as stale even when
  the 30-second `FundingSnapshot` is still fresh; `funding_needs_refresh()` wraps it.
- `refresh_faucet_funding`, `/api/faucet/balance`, and `/api/faucet/status` now refresh when
  the budget day is old, closing the midnight window where `daily_cap_at` returns 0.
- Regression test:
  `faucet::tests::funding_needs_refresh_across_utc_midnight_even_when_snapshot_is_fresh`
  (snapshot 5 s before midnight, still fresh at midnight, needs refresh, cap becomes > 0
  after refresh).

## CEL-03 — Info — wildcard CORS — accepted, documented

`Access-Control-Allow-Origin: *` without `Allow-Credentials` did not prove a data leak.
No auth/forum endpoints are live (`/api/auth/me`, `/api/forum/*` → 404). Restrict origins
explicitly before adding credentialed endpoints.

## CEL-04 — Info — `/api/send` accepts privateKeyHex — accepted, documented

Design risk only; no proof of exploit today. The handler does not log the request body or
private key (only `send_coins failed: {e}` on error). Future work: client-side signing and
server-side endpoint removal; never send private keys to a server.

## Limitations

This is an owner-authorized self-review, not a third-party audit. No claim of "audited" or
"trustless". Findings requiring on-chain transactions (faucet claim abuse, live bridge exit)
were not exploited.
