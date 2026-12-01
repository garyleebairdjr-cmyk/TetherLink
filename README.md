# Tether Link

Read and answer your Android phone's texts, notifications and calls from your
computer. Free software (GPL-3.0). No account, no cloud server, no tracking, no ads:
the phone and the computer talk directly to each other, encrypted.

Status: early development. Developed on Ubuntu; Windows and macOS are planned.

| Folder | What it is |
|---|---|
| `core/` | Rust library: identity, TLS, pairing, message sync, local store |
| `desktop/` | Tauri desktop app |
| `android/` | Kotlin Android app (`:protocol` is plain JVM code, `:app` is the app) |
| `docs/` | Protocol, test guide, known limits |
| `testvectors/` | Values both implementations must reproduce |

"Tether Link" is a working name and may change before any public release.

Start with [docs/TESTING.md](docs/TESTING.md), then [docs/LIMITS.md](docs/LIMITS.md).
