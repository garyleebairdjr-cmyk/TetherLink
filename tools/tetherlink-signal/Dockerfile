# The Tether Link signaling server in a container: one static binary on an empty image.
# Build from the repository root:
#   docker build -f tools/tetherlink-signal/Dockerfile -t tetherlink-signal .
# Run (no disk state; a new key and fingerprint at every start):
#   docker run --rm -p 47300:47300 tetherlink-signal
# Keep the key, so clients keep the same fingerprint:
#   docker run --rm -p 47300:47300 -v tetherlink-signal-key:/key tetherlink-signal --listen 0.0.0.0:47300 --key-dir /key
# Not tested by the project yet: see docs/VIDEO_SELFHOST.md.
FROM rust:1-slim AS build
WORKDIR /src
COPY . .
RUN RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --locked -p tetherlink-signal --target x86_64-unknown-linux-gnu \
 && cp target/x86_64-unknown-linux-gnu/release/tetherlink-signal /tetherlink-signal \
 && mkdir /key

FROM scratch
COPY --from=build /tetherlink-signal /tetherlink-signal
# A new named volume at /key takes this owner, so the server can write its key there.
COPY --from=build --chown=65534:65534 /key /key
USER 65534:65534
EXPOSE 47300/tcp
ENTRYPOINT ["/tetherlink-signal"]
CMD ["--listen", "0.0.0.0:47300"]
