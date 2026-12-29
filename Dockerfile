# syntax=docker/dockerfile:1
# Kve: static (musl) image with no shell, non-root user.
# Cross-compiled with cargo-zigbuild: the build platform compiles for amd64 and arm64 without emulation.

FROM --platform=$BUILDPLATFORM rust:1.91-bookworm AS build
ARG TARGETARCH
ARG ZIG_VERSION=0.16.0
ARG ZIGBUILD_VERSION=0.24.1
RUN apt-get update \
 && apt-get install -y --no-install-recommends python3-pip ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && pip3 install --no-cache-dir --break-system-packages ziglang==${ZIG_VERSION} \
 && cargo install --locked cargo-zigbuild@${ZIGBUILD_VERSION}
RUN case "$TARGETARCH" in \
      amd64) echo x86_64-unknown-linux-musl ;; \
      arm64) echo aarch64-unknown-linux-musl ;; \
      *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
    esac > /rust-target \
 && rustup target add "$(cat /rust-target)"
WORKDIR /src
# Dependencies first, against an empty crate: this layer only changes with Cargo.toml / Cargo.lock,
# so the CI layer cache skips it when only Kve's own code changes. Registry and target stay in
# the layer (not in cache mounts, which CI runners lose between runs).
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && touch src/lib.rs \
 && cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && rm -rf src
COPY src src
COPY web web
# touch: the real sources must look newer than the empty crate built above.
RUN touch src/main.rs src/lib.rs \
 && cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/kve" /kve
# Empty folders of the final image: /data belongs to the app user, /tmp holds SQLite temporary files.
RUN mkdir -p /rootfs/data /rootfs/tmp && chown 65532:65532 /rootfs/data && chmod 1777 /rootfs/tmp

# Binary only, for GitHub releases: docker buildx build --target binary --output type=local,dest=out .
FROM scratch AS binary
COPY --from=build /kve /kve

FROM scratch
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /rootfs/ /
# The path keeps the old name of Kve: the apogee-claude image copies the binary from there.
COPY --from=build /kve /apogee
USER 65532:65532
EXPOSE 8096
VOLUME /data
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD ["/apogee", "healthcheck"]
ENTRYPOINT ["/apogee"]
