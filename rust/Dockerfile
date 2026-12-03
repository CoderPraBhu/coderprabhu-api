# Build context: this directory (rust/). Cloud Build: see ../cloudbuild.yaml.
FROM rust:1-bookworm AS build
WORKDIR /app

# Cache dependencies in their own layer: build once with a stub main.rs.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src target/release/deps/coderprabhu_api*

COPY regexes.yaml ./
COPY src ./src
RUN cargo build --release --locked

# glibc + libgcc only; no shell, no package manager. Runs as uid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /app/target/release/coderprabhu-api /usr/local/bin/coderprabhu-api
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/coderprabhu-api"]
