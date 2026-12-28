FROM rust:1.92-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /app
COPY Cargo.toml Cargo.lock index.html ./
COPY src/ ./src/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --locked --release && cp target/release/icp-query /icp-query

FROM alpine:3.23
COPY --from=build /icp-query /usr/local/bin/icp-query
USER 65534:65534
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
  CMD wget -q -O /dev/null http://127.0.0.1:8000/ || exit 1
ENTRYPOINT ["icp-query"]
CMD ["--host", "0.0.0.0", "--port", "8000"]
