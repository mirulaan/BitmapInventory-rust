# Stage 1: Frontend Vite Build (copies MiniJinja .html templates for Tailwind v4 scan)
FROM node:22-alpine AS assets-builder
WORKDIR /app
COPY package*.json ./
RUN npm ci --prefer-offline --no-audit
COPY resources ./resources
COPY vite.config.js ./
RUN npm run build

# Stage 2: Cargo Chef Base & Dependency Planner
FROM rust:1.86-alpine AS chef
RUN apk add --no-cache musl-dev pkgconfig openssl-dev \
    && cargo install cargo-chef --locked
WORKDIR /app

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY database ./database
RUN cargo chef prepare --recipe-path recipe.json

# Stage 3: Cached Dependency Compile + Release Binary Build
FROM chef AS rust-builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY database ./database
COPY resources/views ./resources/views
RUN cargo build --release --locked

# Stage 4: Minimal Non-Root Production Runtime
FROM alpine:3.21 AS production
RUN apk add --no-cache curl ca-certificates tzdata \
    && addgroup -g 1000 appuser \
    && adduser -u 1000 -G appuser -s /bin/sh -D appuser
WORKDIR /app
COPY --from=rust-builder /app/target/release/bitmap-inventory /usr/local/bin/bitmap-inventory
COPY --from=assets-builder /app/public/build /app/public/build
COPY resources/views /app/resources/views
COPY docker/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh \
    && mkdir -p /app/storage/app/public/products /app/database \
    && chown -R appuser:appuser /app/storage /app/database
USER appuser
EXPOSE 8626
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -f http://127.0.0.1:${PORT:-8626}/up || exit 1
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
CMD ["/usr/local/bin/bitmap-inventory"]
