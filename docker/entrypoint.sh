#!/bin/sh
set -e

export APP_BASE_PATH="${APP_BASE_PATH:-/app}"

if [ "$(id -u)" = "0" ]; then
    mkdir -p "${APP_BASE_PATH}/storage/app/public/products" "${APP_BASE_PATH}/database"
    chown -R appuser:appuser "${APP_BASE_PATH}/storage" "${APP_BASE_PATH}/database"
    exec su-exec appuser "$0" "$@"
fi

mkdir -p "${APP_BASE_PATH}/storage/app/public/products"

if [ -z "${APP_KEY:-}" ]; then
    KEY_FILE="${APP_BASE_PATH}/storage/.app_key"
    if [ -s "$KEY_FILE" ]; then
        export APP_KEY="$(cat "$KEY_FILE")"
    else
        export APP_KEY="base64:$(head -c 32 /dev/urandom | base64 | tr -d '\n')"
        printf '%s\n' "$APP_KEY" > "$KEY_FILE"
    fi
fi

if [ -z "${DATABASE_URL:-}" ]; then
    if [ "${DB_CONNECTION:-pgsql}" = "sqlite" ]; then
        mkdir -p "${APP_BASE_PATH}/database"
        DB_FILE="${DB_DATABASE:-${APP_BASE_PATH}/database/database.sqlite}"
        [ -f "$DB_FILE" ] || touch "$DB_FILE"
        export DATABASE_URL="sqlite://${DB_FILE}?mode=rwc"
    else
        export DATABASE_URL="postgres://${DB_USERNAME:-postgres}:${DB_PASSWORD:-}@${DB_HOST:-127.0.0.1}:${DB_PORT:-5432}/${DB_DATABASE:-mydb}"
    fi
fi

if [ "${RUN_MIGRATIONS:-false}" = "true" ]; then
    echo "Running database migrations..."
    /usr/local/bin/bitmap-inventory migrate --force --no-interaction
fi

exec "$@"
