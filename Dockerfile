# Builds the UniClient backend and runs it in a small Debian image.
FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
# rust-toolchain.toml pins the compiler; rustup installs it on first use.
# GitHub Actions builds this image (see .github/workflows/image.yaml) on a
# runner with extra swap. These can be lowered for machines with little memory.
ARG CARGO_BUILD_JOBS=2
ARG CODEGEN_UNITS=16
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS} \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=${CODEGEN_UNITS} \
    CARGO_PROFILE_RELEASE_DEBUG=false \
    CARGO_PROFILE_RELEASE_INCREMENTAL=false
RUN cargo build --release --locked --bin uniclient-backend

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/uniclient-backend /usr/local/bin/uniclient-backend
ENV BIND_ADDR=0.0.0.0:8080 \
    RUST_LOG=info
EXPOSE 8080
CMD ["uniclient-backend", "serve"]
