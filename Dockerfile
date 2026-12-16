# syntax=docker/dockerfile:1
# Apogee : image statique (musl) sans shell, utilisateur non-root.
# Compilation croisée avec cargo-zigbuild : la plateforme de build compile pour amd64 et arm64 sans émulation.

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
      *) echo "architecture non prise en charge : $TARGETARCH" >&2; exit 1 ;; \
    esac > /rust-target \
 && rustup target add "$(cat /rust-target)"
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY web web
# Cache du registre partagé entre amd64 et arm64 : « locked » évite que les deux builds parallèles le décompressent en même temps.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,id=apogee-target-${TARGETARCH} \
    cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/apogee" /apogee
# Dossiers vides de l'image finale : /data appartient à l'utilisateur de l'appli, /tmp sert aux fichiers temporaires de SQLite.
RUN mkdir -p /rootfs/data /rootfs/tmp && chown 65532:65532 /rootfs/data && chmod 1777 /rootfs/tmp

# Binaire seul, pour les releases GitHub : docker buildx build --target binary --output type=local,dest=out .
FROM scratch AS binary
COPY --from=build /apogee /apogee

FROM scratch
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /rootfs/ /
COPY --from=build /apogee /apogee
USER 65532:65532
ENV APOGEE_DATA_DIR=/data
EXPOSE 8096
VOLUME /data
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD ["/apogee", "healthcheck"]
ENTRYPOINT ["/apogee"]
