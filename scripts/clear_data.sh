#!/usr/bin/env bash
# Deletes all data from the QAMS database, keeping its tables and migration
# history (_sqlx_migrations), so the server starts up empty and working.
#
# Uses DATABASE_URL from the environment, or else from qams_server/.env.
# Backs the database up first, shows what will be deleted and asks you to
# type the database name to confirm.
#
# Usage: scripts/clear_data.sh [--dry-run] [--yes] [--no-backup]
#   --dry-run    Show what would be deleted, change nothing.
#   --yes        Don't ask for confirmation (for scripts).
#   --no-backup  Skip the backup.

set -euo pipefail

SERVER_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BACKUP_DIR="$SERVER_DIR/backups"
KEEP_TABLE="_sqlx_migrations"

dry_run=false
assume_yes=false
backup=true

for arg in "$@"; do
    case "$arg" in
        --dry-run)   dry_run=true ;;
        --yes|-y)    assume_yes=true ;;
        --no-backup) backup=false ;;
        -h|--help)   sed -n '2,13p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *)           echo "Unknown option: $arg (see --help)" >&2; exit 2 ;;
    esac
done

# ── Connection details ────────────────────────────────────────────────────────

if [[ -z "${DATABASE_URL:-}" && -f "$SERVER_DIR/.env" ]]; then
    DATABASE_URL="$(grep -E '^[[:space:]]*DATABASE_URL=' "$SERVER_DIR/.env" | tail -n1 | cut -d= -f2- | tr -d '"'"'"'\r')"
fi
if [[ -z "${DATABASE_URL:-}" ]]; then
    echo "DATABASE_URL is not set (and not found in $SERVER_DIR/.env)" >&2
    exit 1
fi

# mysql|mariadb://user[:password]@host[:port]/database[?params]
url_re='^(mysql|mariadb)://([^:@/]+)(:([^@]*))?@([^:/?]+)(:([0-9]+))?/([^/?]+)'
if [[ ! "$DATABASE_URL" =~ $url_re ]]; then
    echo "Couldn't read DATABASE_URL; expected mysql://user:password@host:port/database" >&2
    exit 1
fi

# URLs percent-encode special characters in the user and password.
urldecode() { local s="${1//+/ }"; printf '%b' "${s//%/\\x}"; }

db_user="$(urldecode "${BASH_REMATCH[2]}")"
db_pass="$(urldecode "${BASH_REMATCH[4]}")"
db_host="${BASH_REMATCH[5]}"
db_port="${BASH_REMATCH[7]:-3306}"
db_name="$(urldecode "${BASH_REMATCH[8]}")"

client="$(command -v mariadb || command -v mysql || true)"
dumper="$(command -v mariadb-dump || command -v mysqldump || true)"
if [[ -z "$client" ]]; then
    echo "Neither 'mariadb' nor 'mysql' client found" >&2
    exit 1
fi

# Pass credentials in a private options file, not on the command line where
# other users could see them in the process list.
creds="$(mktemp)"
trap 'rm -f "$creds"' EXIT
chmod 600 "$creds"
printf '[client]\nuser=%s\npassword=%s\nhost=%s\nport=%s\n' \
    "$db_user" "$db_pass" "$db_host" "$db_port" > "$creds"

sql() { "$client" --defaults-extra-file="$creds" --batch --skip-column-names "$db_name" "$@"; }

# ── What's there ──────────────────────────────────────────────────────────────

if ! sql -e 'SELECT 1' > /dev/null; then
    echo "Couldn't connect to database '$db_name' on $db_host:$db_port" >&2
    exit 1
fi

mapfile -t tables < <(sql -e "
    SELECT table_name FROM information_schema.tables
    WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'
      AND table_name <> '$KEEP_TABLE'
    ORDER BY table_name")

if [[ ${#tables[@]} -eq 0 ]]; then
    echo "No tables found in '$db_name'. Have the migrations been run?"
    exit 0
fi

echo "Database: $db_name on $db_host:$db_port"
echo
total=0
for t in "${tables[@]}"; do
    n="$(sql -e "SELECT COUNT(*) FROM \`$t\`")"
    total=$((total + n))
    printf '  %-28s %6s rows\n' "$t" "$n"
done
printf '  %-28s %6s\n' "$KEEP_TABLE" "(kept)"
echo

if [[ $total -eq 0 ]]; then
    echo "The database is already empty. Nothing to do."
    exit 0
fi

if $dry_run; then
    echo "Dry run: $total rows would be deleted. Nothing was changed."
    exit 0
fi

if ! $assume_yes; then
    echo "This permanently deletes all $total rows above."
    read -r -p "Type the database name ($db_name) to confirm: " answer
    if [[ "$answer" != "$db_name" ]]; then
        echo "Cancelled. Nothing was changed."
        exit 1
    fi
fi

# ── Backup ────────────────────────────────────────────────────────────────────

if $backup; then
    if [[ -z "$dumper" ]]; then
        echo "Neither 'mariadb-dump' nor 'mysqldump' found; can't back up." >&2
        echo "Install one, or re-run with --no-backup." >&2
        exit 1
    fi
    mkdir -p "$BACKUP_DIR"
    backup_file="$BACKUP_DIR/$db_name-$(date +%Y%m%d-%H%M%S).sql"
    "$dumper" --defaults-extra-file="$creds" --single-transaction --no-tablespaces \
        "$db_name" > "$backup_file"
    chmod 600 "$backup_file"
    echo "Backed up to $backup_file"
fi

# ── Clear ─────────────────────────────────────────────────────────────────────

statements="SET FOREIGN_KEY_CHECKS = 0;"
for t in "${tables[@]}"; do
    statements+=" TRUNCATE TABLE \`$t\`;"
done
statements+=" SET FOREIGN_KEY_CHECKS = 1;"
sql -e "$statements"

remaining=0
for t in "${tables[@]}"; do
    remaining=$((remaining + $(sql -e "SELECT COUNT(*) FROM \`$t\`")))
done
if [[ $remaining -ne 0 ]]; then
    echo "Something went wrong: $remaining rows remain." >&2
    exit 1
fi

echo "Deleted $total rows from ${#tables[@]} tables. $KEEP_TABLE was kept."
if $backup; then
    echo "To restore: $(basename "$client") -h $db_host -P $db_port -u $db_user -p $db_name < $backup_file"
fi
