# Rust vs Java, using this API as the example

This API used to be a Spring Boot app; it is now Rust. The Java code is kept on the `prerust` branch
(`src/main/java` there), so both versions can be read side by side.
This page walks through the differences a Java developer notices first, with pointers into both.

| Java file (branch `prerust`) | Rust counterpart |
|------------------------------|------------------|
| `CoderprabhuApiApplication` | `src/main.rs` (`main`, runtime, shutdown) |
| `IndexController`, `VisitorController`, `VisitorService` | `src/routes.rs` |
| `VisitorRepository`, `VisitorTemplate`, `MongoConfig` | `src/store.rs` |
| `uap-java` `Parser` bean | `src/device.rs` |
| `application.yaml` / `application-prod.yaml` | env vars read in `main.rs` (`mongodb_uri`) |
| `build.gradle` | `Cargo.toml` |
| Jib image | `Dockerfile` |

## 1. Memory: garbage collector vs ownership

**Java.** Objects live on a heap. The GC finds the ones nobody references any more and frees them,
later, in bulk. You pay for that with headroom: the heap has to be bigger than the live data, and the
JVM itself needs metaspace (class metadata), a code cache (JIT output), thread stacks and GC structures.
That is why `k8s/coderprabhu-api-deployment.yaml` has a whole block of tuning flags (`-Xmx50m`,
`-XX:MaxMetaspaceSize=65M`, `-XX:ReservedCodeCacheSize=40M`, ...) and still needs a 250Mi limit.

**Rust.** Every value has exactly one owner. When the owner goes out of scope, the value is freed right
there (the compiler inserts the `drop`). No GC, no heap headroom, no runtime.

```rust
// routes.rs, visit(): `doc` owns the strings; they are *moved* into the response, not copied.
Ok(Json(Visit {
    device: doc.device,   // move: `doc.device` can't be used after this line
    id: doc.id.to_hex(),
    ip: doc.ip,
    ...
}))
// `doc` is dropped at the end of the function: its memory is freed immediately.
```

**Borrowing** is how you use a value without taking ownership: `&T` (shared, read-only, many at once)
or `&mut T` (exclusive, one at a time). The compiler (the "borrow checker") proves at compile time that
no reference outlives the value and that nobody mutates data someone else is reading. In Java the same
mistakes are runtime bugs (`ConcurrentModificationException`, data races); in Rust they don't compile.

```rust
// store.rs: `insert` only *borrows* the visitor (&VisitorDoc), so the caller still owns it afterwards.
pub async fn insert(&self, visitor: &VisitorDoc) -> mongodb::error::Result<()>
```

## 2. `null` and exceptions vs `Option` and `Result`

**Java.** Any reference can be `null`, and any call can throw. The Java app has a live example:
`/visit` without a `User-Agent` header passes `null` into `parser.parse(...)` and returns a 500.
Also, `client.userAgent.major` is `null` for `curl`, and string concatenation silently turns it into
the text `"null"` (`curl 8.18 - Other null.null`).

**Rust.** There is no `null`. A value that may be missing has type `Option<T>` (`Some(v)` or `None`),
and the compiler makes you handle `None` before you can use the value:

```rust
// routes.rs: a missing header is just None; we decide what it means, right here.
let user_agent = headers.get(header::USER_AGENT)
    .and_then(|v| v.to_str().ok())
    .unwrap_or("");
```

```rust
// device.rs: the port keeps the Java output on purpose, but it has to *say* so.
b_major.unwrap_or("null"),
```

Errors are values too: `Result<T, E>` is `Ok(v)` or `Err(e)`. The `?` operator means "if this is an
`Err`, return it to my caller", which plays the role of a checked exception that you can't forget:

```rust
// routes.rs: if MongoDB fails, `?` converts the error into ApiError, which renders a 500.
state.store.insert(&doc).await?;
```

`impl From<mongodb::error::Error> for ApiError` is what lets `?` do that conversion, much like a
Spring `@ExceptionHandler`, but resolved at compile time.

## 3. Interfaces vs traits

**Java.** `VisitorRepository extends MongoRepository<Visitor, String>`: Spring generates the
implementation at runtime through proxies and reflection.

**Rust.** Traits are interfaces, but implementations are ordinary code you can read, and generics are
compiled per type ("monomorphised"), so calls are direct, with no proxy or reflection. Examples here:

- `impl IntoResponse for ApiError` (routes.rs): "this type can become an HTTP response", the way a
  Spring `HttpMessageConverter` knows how to write a type.
- `#[derive(Serialize, Deserialize)]` (store.rs): generates trait implementations at compile time.
- `impl From<...> for ApiError`: the standard conversion trait.

## 4. Servlet threads vs async/await on tokio

**Java (Tomcat).** One thread per in-flight request. While a thread waits for MongoDB it is blocked
and can do nothing else. `server.tomcat.threads.max: 2` means at most 2 requests at a time.

**Rust (tokio + axum).** Handlers are `async fn`. `.await` on a MongoDB call *suspends* the request
and frees the thread for other requests; tokio resumes it when the reply arrives. With
`worker_threads = 2` (main.rs), the same 2 threads serve hundreds of concurrent requests.

```rust
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() { ... }
```

Graceful shutdown (`server.shutdown: graceful` in Spring) is `axum::serve(...).with_graceful_shutdown(...)`:
on SIGTERM, stop accepting, finish in-flight requests, exit.

## 5. Dependency injection vs passing state explicitly

**Java.** `@Autowired VisitorService visitorService;`: the Spring container builds the object graph
at startup by scanning annotations.

**Rust.** No container. `main` builds the pieces and hands them to the router; handlers declare what they
need in their signature, and axum's extractors provide it:

```rust
// main.rs
let app = routes::router(Arc::new(AppState { store, parser }));

// routes.rs: the handler asks for state, the client address and the headers.
async fn visit(
    State(state): State<Arc<AppState>>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<Visit>, ApiError>
```

`Arc` ("atomically reference-counted") is how several threads share one read-only value: the
equivalent of a singleton bean, without the container. If a handler asks for something that isn't
provided, the build fails; in Spring that's a startup failure (`NoSuchBeanDefinitionException`).

## 6. Jackson + Lombok vs serde

**Java.** `@Data` (Lombok) generates getters and setters; Jackson reads them through reflection at runtime.

**Rust.** `#[derive(Serialize)]` generates the JSON code at compile time. Renames are attributes:

```rust
#[derive(Serialize)]
pub struct Visit {
    device: String,
    id: String,
    ip: String,
    #[serde(rename = "zonedDateTime")]
    zoned_date_time: String,
}
```

The same derive handles BSON for MongoDB (`VisitorDoc` in store.rs), so there is no separate
`Converter` class like `ZonedDateTimeWriteConverter`.

## 7. Gradle vs Cargo

| Gradle | Cargo |
|--------|-------|
| `build.gradle` | `Cargo.toml` |
| (dependency locking, rarely used) | `Cargo.lock` (always used for apps; commit it) |
| `./gradlew build` | `cargo build --release` |
| `./gradlew test` | `cargo test` |
| Checkstyle / SpotBugs | `cargo clippy` (lints), `cargo fmt` (formatter, one official style) |
| `./gradlew bootRun` | `cargo run` |
| `./gradlew dependencyUpdates` | `cargo update --dry-run --verbose` |
| Maven Central | crates.io |

Unit tests live in the same file as the code, in a `#[cfg(test)] mod tests` block that is compiled
only for `cargo test` (see the bottom of `device.rs` and `routes.rs`).

## 8. JVM vs a native binary

**Java.** The jar holds bytecode. At startup the JVM loads classes, Spring scans the classpath, builds
the context and creates proxies, and the JIT compiles hot code as it runs. That is where the startup
time and the probe delays (`initialDelaySeconds: 40/60`) come from.

**Rust.** `cargo build --release` produces one native executable with everything compiled in, even
`regexes.yaml` (`include_str!` in device.rs). The container is that binary on a distroless base:
no JVM, no shell. Startup is parsing the regexes plus opening the listener, which takes well under a second.

## 9. Why memory is so much lower

Measured locally on the same machine and database (RSS at idle, then after 500 requests, 20 at a time):

| | idle | after burst | startup |
|---|---|---|---|
| Java (prod `JAVA_TOOL_OPTIONS`) | 178 MB | 188 MB | 3.5 s |
| Rust (release build) | 26 MB | 27 MB | 86 ms |

The pod's memory limit went from 250Mi to 64Mi. Where the JVM's memory goes, and why Rust doesn't pay it:

- **Heap headroom.** A GC needs free space to work in; Rust frees memory at the point of last use.
- **Metaspace and code cache.** Class metadata and JIT-compiled code; Rust is compiled ahead of time.
- **Framework objects.** The Spring context, proxies and auto-configuration beans; axum is a thin library.
- **Threads.** Tomcat plus the GC and JIT threads, each with a stack; here, 2 tokio workers.

## 10. Behaviour differences in the port

- `/visit` without a `User-Agent`: Java returned 500; Rust records `Other null.null - Other null.null`.
- `zonedDateTime`: Java built it from `LocalDateTime.now()` (the container's UTC clock) and then
  *labelled* it `America/Los_Angeles`, so stored instants were 7-8 hours in the future. Rust takes the
  real instant (`Utc::now()`) and converts it to Los Angeles time. The response format is unchanged.
- Spring Data's `_class` field is not written to new documents; nothing reads it.
- The IPv6 loopback prints as `::1` instead of Java's `0:0:0:0:0:0:0:1` (only seen locally;
  behind the load balancer the IP comes from `X-Forwarded-For`).
- Unknown paths return an empty 404 instead of Spring's JSON error body.
- User-Agent regexes come from current uap-core (embedded from `regexes.yaml`), which is newer than
  the copy bundled in `uap-java` 1.6.1, so very new browsers may get better names.
