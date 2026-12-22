# Threat Model

## 1. Assets

- Integrity and authenticity of command execution.
- Integrity of persisted checkpoint state.
- Availability of the onboard scheduler and telemetry pipeline.
- Confidentiality of the command key and of any sensitive parameters.

## 2. Adversaries and entry points

| Adversary | Capability | Entry point |
|---|---|---|
| Network attacker | Inject, replay, reorder, corrupt, drop command frames | simulated ground-to-space link |
| Malformed telemetry source | Send arbitrary bytes | frame/packet decoders |
| Local attacker | Modify checkpoint files | HAL storage |
| Resource attacker | Flood commands/telemetry | bounded queues, nonce window |
| Operator error | Wrong command parameters | command validation |

Out of scope: physical access to the spacecraft, side channels, key
compromise on the ground, supply chain attacks.

## 3. Controls

- **Authentication:** HMAC-SHA256 over the canonical command encoding using a
  pre-shared key (RustCrypto `hmac` + `sha2`). Constant-time tag comparison is
  provided by the `hmac` crate's `verify_slice`.
- **Replay protection:** monotonically tracked nonces with an acceptance
  window; expired nonces are evicted; a replayed nonce is rejected and audited.
- **Freshness:** issue time and expiry time are checked against the receiver's
  mission clock; commands outside the window are rejected.
- **Authorization:** role-based allow-list per command id; unknown commands and
  unknown roles are rejected.
- **Parameter validation:** per-command typed ranges; invalid values reject the
  whole command.
- **Idempotency:** request id maps to a bounded cache of outcomes; a repeated
  request returns the recorded outcome without re-execution.
- **Checkpoint integrity:** CRC-32 for accidental corruption plus SHA-256 for
  content integrity; atomic replacement; validation before restore.
- **Resource limits:** bounded queues, bounded nonce/request caches, bounded
  audit log; overflow is counted and old entries evicted deterministically.
- **Log hygiene:** audit records contain command id, request id, role,
  outcome, and timestamps - never the key or the raw tag.

## 4. Residual risks

- Pre-shared symmetric key: compromise of ground or spacecraft key breaks
  authentication. Key rotation is not implemented.
- No encryption: command parameters are authenticated but not confidential.
- The local dashboard/HTTP API is unauthenticated and localhost-only.
- SHA-256/HMAC protect integrity, not availability; flooding is handled only
  by bounded resources and rate accounting.
- The simulated link does not implement a full CCSDS/SDLS security stack.

## 5. Security assumptions

The mission clock on the spacecraft is trusted and monotonic for the
acceptance window; the ground station is trusted to hold the key; the host
filesystem provides atomic rename; RustCrypto crates are not backdoored.
