FROM rust:bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY examples/convert-current.rs ./examples/convert-current.rs
RUN cargo build --release --locked --no-default-features --features server --bin snepit-sync-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -m 0700 -o nobody -g nogroup /var/lib/snepit
COPY --from=build /src/target/release/snepit-sync-server /usr/local/bin/
USER nobody:nogroup
CMD ["snepit-sync-server"]
