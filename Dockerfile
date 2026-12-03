# Build context: the repo root (see .dockerignore). Cloud Build: see cloudbuild.yaml.
FROM rust:1-bookworm AS build
WORKDIR /app

# Cache dependencies in their own layer: build once with a stub main.rs.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src

COPY regexes.yaml ./
COPY src ./src
# COPY keeps the files' mtimes from the build context (the git checkout), which are older than
# the stub build above, so cargo would treat the stub binary as up to date and skip the real
# build. Touching main.rs forces it.
RUN touch src/main.rs && cargo build --release --locked
# Smoke test: the real server keeps running until timeout kills it (exit 124);
# a stub binary would exit 0 at once and fail the image build.
RUN timeout 3 ./target/release/coderprabhu-api; test $? -eq 124

# glibc + libgcc only; no shell, no package manager. Runs as uid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /app/target/release/coderprabhu-api /usr/local/bin/coderprabhu-api
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/coderprabhu-api"]
