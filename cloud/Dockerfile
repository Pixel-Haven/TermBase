# syntax=docker/dockerfile:1.7
FROM golang:1.26-alpine AS builder

WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download

COPY . .
ARG TARGETOS
ARG TARGETARCH
ARG VERSION=1.0.0

RUN CGO_ENABLED=0 GOOS=${TARGETOS:-linux} GOARCH=${TARGETARCH:-$(go env GOARCH)} \
    go build -trimpath \
    -ldflags="-s -w -X github.com/Pixel-Haven/TermBase/cloud/internal/config.DefaultVersion=${VERSION}" \
    -o /out/termbase-cloud ./cmd/termbase-cloud

FROM alpine:3.21

RUN apk add --no-cache ca-certificates tzdata wget \
    && addgroup -S termbase \
    && adduser -S -G termbase termbase

LABEL org.opencontainers.image.title="termbase-cloud" \
      org.opencontainers.image.description="TermBase dual-mode Zero-Knowledge E2EE Sync & Vault API (PROFILE=saas|selfhosted)" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/Pixel-Haven/TermBase"

COPY --from=builder /out/termbase-cloud /termbase-cloud
USER termbase

ENV PROFILE=selfhosted \
    LISTEN_ADDR=:8080 \
    CLIENT_IP_MODE=none

EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=10s --retries=3 \
  CMD ["/termbase-cloud", "healthcheck"]

ENTRYPOINT ["/termbase-cloud"]
CMD ["serve"]
