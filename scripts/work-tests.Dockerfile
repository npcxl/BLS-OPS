# Run from the repository root with Docker Desktop in Linux mode.
# docker build -f scripts/work-tests.Dockerfile -t bls-work-tests .
# docker run --rm --network none --cpus 2 --memory 2g bls-work-tests
# Only the five portable Rust libraries are tested here. GPUI and Windows
# integrations remain in the native Windows workflow.
ARG ALPINE=alpine:3.24
FROM ${ALPINE} AS build
ARG APK_MIRROR=https://dl-cdn.alpinelinux.org/alpine
RUN branch=$(cut -d. -f1,2 /etc/alpine-release) && \
    echo "$APK_MIRROR/v$branch/main" > /tmp/work-repos && \
    apk --repositories-file /tmp/work-repos add --no-cache cargo rust build-base cmake perl pkgconf openssl-dev
WORKDIR /work
ENV CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_HOME=/cargo
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
# Keep the original workspace and lockfile. The two desktop crates need only
# their manifests and target paths for Cargo to resolve the workspace.
RUN mkdir -p crates/app/src crates/ui/src && touch crates/app/src/main.rs crates/ui/src/lib.rs
ENV PACKAGES="-p rust-ops-common -p rust-ops-storage -p rust-ops-ai -p rust-ops-ssh -p rust-ops-agent"
RUN --mount=type=cache,id=bls-work-registry,target=/cargo/registry \
    cargo tree --locked $PACKAGES > /dev/null
RUN --network=none --mount=type=cache,id=bls-work-registry,target=/cargo/registry \
    --mount=type=cache,id=bls-work-target,target=/work/target \
    set -eu; mkdir /tests; \
    cargo test --frozen --lib --no-run $PACKAGES --message-format=json > /tmp/artifacts.json; \
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' /tmp/artifacts.json | while read -r exe; do cp "$exe" /tests/; done; \
    test "$(ls /tests | wc -l)" -eq 5

FROM ${ALPINE}
COPY --from=build /tests/ /tests/
USER 65534:65534
ENV HOME=/tmp BLS_OPS_WINDOWS_DATA_DIR=/tmp/work
WORKDIR /tmp
CMD ["sh", "-ec", "for suite in /tests/*; do echo \"Running $suite\"; \"$suite\" --test-threads=2; done"]
