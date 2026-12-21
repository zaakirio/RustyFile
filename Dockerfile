FROM node:24-alpine AS frontend
RUN npm install -g pnpm@12.21.0
WORKDIR /app/frontend
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/.npmrc ./
RUN pnpm install --frozen-lockfile
COPY frontend/ .
RUN pnpm run build

FROM rust:1.91.0-alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY src/ src/
COPY migrations/ migrations/
COPY --from=frontend /app/frontend/dist frontend/dist
RUN cargo build --release --locked

FROM alpine:3.23
RUN apk add --no-cache ca-certificates ffmpeg \
    && adduser -D -u 1000 rustyfile \
    && mkdir -p /data /config \
    && chown rustyfile:rustyfile /data /config
COPY --from=builder /app/target/release/rustyfile /usr/local/bin/rustyfile

USER rustyfile
ENV RUSTYFILE_HOST=0.0.0.0
ENV RUSTYFILE_PORT=80
ENV RUSTYFILE_ROOT=/data
ENV RUSTYFILE_DATA_DIR=/config
ENV RUSTYFILE_CACHE_DIR=/config/cache

EXPOSE 80
VOLUME ["/data", "/config"]

HEALTHCHECK --interval=30s --timeout=3s CMD wget -q --spider http://127.0.0.1:80/api/health || exit 1

ENTRYPOINT ["rustyfile"]
