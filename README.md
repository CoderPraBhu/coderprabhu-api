This repository holds API code for https://coderprabhu.com

Git Repo for UI: https://github.com/CoderPraBhu/coderprabhu-ui  
This Repo for API: https://github.com/CoderPraBhu/coderprabhu-api  
Git Repo for K8S: https://github.com/CoderPraBhu/coderprabhu-k8s  

The API is written in Rust (axum + tokio + MongoDB). It was a Spring Boot app until December 2026;
that code is on the `prerust` branch, and [docs/RUST_VS_JAVA.md](docs/RUST_VS_JAVA.md) walks through the port.

# Commands:
## Build, test, run
```
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings
./target/release/coderprabhu-api        # :8080, MongoDB at mongodb://localhost:27017
RUST_LOG=debug ./target/release/coderprabhu-api
```

## Image build and deploy
Cloud Build builds the `Dockerfile`, pushes `gcr.io/all-projects-292200/coderprabhu-api:latest` (and `:$BUILD_ID`)
and applies `k8s/`:
```
gcloud builds submit --config cloudbuild.yaml . --region=us-west1
```
Run the image locally:
```
docker build -t coderprabhu-api .
docker run -p 8080:8080 -e MONGODB_URI=mongodb://host.docker.internal:27017 coderprabhu-api
```

# Curl commands:
````
curl https://api.coderprabhu.com
curl https://api.coderprabhu.com/hello
curl https://api.coderprabhu.com/count
curl https://api.coderprabhu.com/unique
curl https://api.coderprabhu.com/actuator/health/liveness
curl -I localhost:8080/actuator/health/readiness
curl -I localhost:8080/actuator/health/liveness
````
# more commands:
````
kubectl get pods -l app=coderprabhu-api
kubectl top pods -l app=coderprabhu-api
kubectl logs deployment/coderprabhu-api-app --tail=60
kubectl rollout status deployment/coderprabhu-api-app
ab -n 2000 -c 6 https://api.coderprabhu.com/count
````
