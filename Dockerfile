# Builds the UniClient backend and runs it in a small Debian image.
FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
# rust-toolchain.toml pins the compiler; rustup installs it on first use.
# Render's build machines stop at 8 GB of memory. One job at a time, many small
# code units and no
# debug info keep the build under that; it takes longer but finishes.
ENV CARGO_BUILD_JOBS=1 \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 \
    CARGO_PROFILE_RELEASE_DEBUG=false \
    CARGO_PROFILE_RELEASE_INCREMENTAL=false \
    CARGO_PROFILE_RELEASE_LTO=false
RUN cargo build --release --locked --bin uniclient-backend

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/uniclient-backend /usr/local/bin/uniclient-backend
ENV BIND_ADDR=0.0.0.0:8080 \
    RUST_LOG=info
EXPOSE 8080
CMD ["uniclient-backend", "serve"]
