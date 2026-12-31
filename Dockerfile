# One image per product, and one that runs them all. Choose it with PRODUCT: on-call,
# catalog, work, docs, hub or suite.
#   docker build --build-arg PRODUCT=suite --tag polder-suite .

FROM oven/bun:1.5.0-slim AS web
WORKDIR /src/web
COPY assets/ ../assets/
COPY web/ ./
RUN bun install --frozen-lockfile && bun run build

FROM rust:1.101.0-slim-trixie AS build
# Use the Rust of this image, without the extra parts in rust-toolchain.toml.
ENV RUSTUP_TOOLCHAIN=1.101.0
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY products/ products/
COPY xtask/ xtask/
# A release build puts the screens inside the program.
COPY --from=web /src/web/ web/
# All programs in one step, so that the images share this work.
RUN cargo build --release --locked \
    --package polder-on-call --package polder-catalog --package polder-work --package polder-docs \
    --package polder-hub --package polder-suite

FROM debian:trixie-slim
# A product calls Polder Hub over https, and checks it with these certificates.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates tini \
    && rm -rf /var/lib/apt/lists/*
ARG PRODUCT
COPY --from=build /src/target/release/polder-${PRODUCT:?} /usr/local/bin/polder
COPY LICENSE /usr/share/doc/polder/LICENSE
USER 65532:65532
ENV LISTEN_ADDR=0.0.0.0:4100
EXPOSE 4100
# Without tini the program ignores the signal to stop, and is killed after a delay.
ENTRYPOINT ["tini", "--", "polder"]
