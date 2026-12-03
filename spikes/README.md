# spikes/ — THROWAWAY experiments

Phase 0 experiments for video calls (see docs/VIDEO_DESIGN.md). Nothing here is shipped, built by
the app or run by scripts/test.sh. They use synthetic media only: canvas test patterns, oscillators,
and WebKit's mock capture devices. No real camera, microphone or screen is read or recorded.

- `webview/` — what the system WebKitGTK (the Linux Tauri webview) can do for WebRTC.
- `tauri/` — the same probe inside the real Tauri app window (`--video-spike` debug flag).
- `str0m/` — str0m (pure Rust WebRTC) against Chromium's libwebrtc: `cd spikes/str0m && cargo build --release && node interop.mjs`.
- `vectors/` — writes `testvectors/video-v1.json` (identity binding and signaling envelope, test keys only).

Run the webview probe: `python3 spikes/webview/probe.py --mock [--display]`. The Tauri one:
`cd spikes/tauri && CARGO_TARGET_DIR=../../target cargo build --features custom-protocol && ../../target/debug/video-spike --mock [--display]`.
