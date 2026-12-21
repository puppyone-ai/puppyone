# TURN permission deadline

Upstream is webrtc-ice 0.17.3, webrtc-rs/webrtc commit `a3c3f4dff44f2c935be3535ae94330770cd50dbd`, directory `ice`. The original crates.io checksum is `637ddc05fdc7d3da6471961433e18511c8544abd19c7519dac0899fde2ff84ec`.

In `src/agent/agent_internal.rs`, a STUN write through a relay has a 1.5 s deadline. The first write may need a TURN CreatePermission round trip. Cancelling the future after 100 ms can discard every reply on a high latency route. Ordinary UDP writes keep their upstream 100 ms limit and TCP behavior is unchanged.

The regression in `src/agent/agent_stun_send_test.rs` checks that a relay write remains pending after 250 ms and still times out. Reevaluate this patch when upgrading ICE.

```sh
cargo test --manifest-path vendor/webrtc-ice/Cargo.toml --lib agent_stun_send_test
```
