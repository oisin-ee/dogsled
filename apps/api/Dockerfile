# The gateway image: `api-cli` alone, without either portal bundle.
# Build from the repository root, which .dockerignore limits to the Cargo
# workspace:
#   docker build --platform linux/amd64 -f apps/api/Dockerfile .
# The builder's Rust equals the channel of rust-toolchain.toml. That file is
# not in the context: it would make rustup add the Wasm and mobile targets.
FROM rust:1.99.1-slim-bookworm AS builder

# CA certificates for the crate and Git downloads, and the C toolchain that
# links the binary (.cargo/config.toml names `cc` as the linker).
RUN apt-get update \
  && apt-get install --yes --no-install-recommends ca-certificates gcc libc6-dev \
  && rm -rf /var/lib/apt/lists/*

# Bound the parallel rustc processes, so a small builder does not run out of
# memory.
ARG CARGO_BUILD_JOBS=4
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS} \
  CARGO_TERM_COLOR=never

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo/config.toml .cargo/template.toml .cargo/
# Cargo loads every workspace member to resolve the workspace, so each member
# is copied, though only `api`, `migration` and `dogsled-contract` compile.
COPY crates crates
COPY apps/dogsled apps/dogsled
COPY apps/web apps/web
COPY apps/api apps/api

RUN cargo build --release --locked -p api --bin api-cli \
  && cp target/release/api-cli /usr/local/bin/api-cli

FROM debian:bookworm-slim

# rustls reads the system roots for Auth and SMTP.
RUN apt-get update \
  && apt-get install --yes --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/app
COPY --from=builder /usr/local/bin/api-cli ./api-cli
COPY apps/api/config ./config

# Fail the build when the runtime lacks a library that api-cli links.
RUN ldd ./api-cli && ! ldd ./api-cli | grep --quiet 'not found'

USER 10001:10001
EXPOSE 5150
ENTRYPOINT ["/usr/app/api-cli"]
CMD ["start", "--environment", "production"]
