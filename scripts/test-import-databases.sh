#!/usr/bin/env bash
# Starts a throwaway Postgres and MariaDB with old-company data, then runs the database import tests against them.
# Needs postgresql-16 and mariadb-server installed; run as root or as a user who can start them.
set -euo pipefail
cd "$(dirname "$0")/.."
T=$(mktemp -d); trap 'pg_ctl -D "$T/pg" stop -m fast >/dev/null 2>&1 || true; kill "${MYPID:-0}" 2>/dev/null || true; rm -rf "$T"' EXIT
chmod 755 "$T"
PGBIN=$(ls -d /usr/lib/postgresql/*/bin | tail -1); export PATH="$PGBIN:$PATH"
AS=""; [ "$(id -u)" = 0 ] && { chown postgres "$T"; AS="su postgres -c"; }
run() { if [ -n "$AS" ]; then su postgres -s /bin/bash -c "export PATH=$PATH; $*"; else bash -c "$*"; fi; }
run "initdb -D $T/pg -A trust >/dev/null && pg_ctl -D $T/pg -o '-p 54399 -k $T -c listen_addresses=127.0.0.1' -l $T/pg.log -w start >/dev/null"
run "psql -h 127.0.0.1 -p 54399 -d postgres -q <<'SQL'
CREATE ROLE ergon LOGIN PASSWORD 'secretpass';
CREATE DATABASE oldco OWNER ergon;
SQL"
run "psql -h 127.0.0.1 -p 54399 -U ergon -d oldco -q <<'SQL'
CREATE TABLE jobs(id int, customer text, total numeric(10,2), done boolean, created date);
INSERT INTO jobs VALUES (1,'Hartford Schools',1200.50,true,'2019-03-04'),(2,'Acme',87,false,NULL);
CREATE TABLE notes(id int, text text);
INSERT INTO notes VALUES (1,E'comma, and \"quote\"\nnewline'),(2,'Bleacher set for café');
SQL"
sed -i 's/^host.*all.*127.0.0.1.*/host all all 127.0.0.1\/32 md5/' "$T/pg/pg_hba.conf" && run "pg_ctl -D $T/pg reload >/dev/null"
export ERGON_TEST_PG_URL="postgres://ergon:secretpass@127.0.0.1:54399/oldco?sslmode=disable"
# MariaDB
mkdir -p "$T/my"; [ "$(id -u)" = 0 ] && chown mysql "$T/my"
mariadb-install-db --user="${MYSQL_USER:-mysql}" --datadir="$T/my" >/dev/null 2>&1
(mariadbd --user="${MYSQL_USER:-mysql}" --datadir="$T/my" --port=54398 --bind-address=127.0.0.1 --socket="$T/my/my.sock" --pid-file="$T/my/my.pid" --innodb-use-native-aio=0 --innodb-buffer-pool-size=64M >"$T/my.log" 2>&1 & echo $! >"$T/mypid")
MYPID=$(cat "$T/mypid"); for _ in $(seq 240); do mariadb -S "$T/my/my.sock" -e 'select 1' >/dev/null 2>&1 && break; sleep 0.5; done
mariadb --default-character-set=utf8mb4 -S "$T/my/my.sock" <<'SQL'
CREATE DATABASE oldco CHARACTER SET utf8mb4;
CREATE USER 'ergon'@'%' IDENTIFIED BY 'secretpass'; CREATE USER 'ergon'@'localhost' IDENTIFIED BY 'secretpass';
GRANT ALL ON oldco.* TO 'ergon'@'%'; GRANT ALL ON oldco.* TO 'ergon'@'localhost';
USE oldco;
CREATE TABLE jobs(id int, customer text, total decimal(10,2), done boolean, created date);
INSERT INTO jobs VALUES (1,'Hartford Schools',1200.50,true,'2019-03-04'),(2,'Acme',87,false,NULL);
CREATE TABLE notes(id int, text text);
INSERT INTO notes VALUES (1,'comma, and "quote"\nnewline'),(2,'Bleacher set for café');
SQL
export ERGON_TEST_MYSQL_URL="mysql://ergon:secretpass@127.0.0.1:54398/oldco"
# SQL Server, when Docker is available (the image is about 1.5 GB)
if docker info >/dev/null 2>&1; then
  trap 'docker rm -f ergon-mssql-test >/dev/null 2>&1; pg_ctl -D "$T/pg" stop -m fast >/dev/null 2>&1 || true; kill "${MYPID:-0}" 2>/dev/null || true; rm -rf "$T"' EXIT
  docker rm -f ergon-mssql-test >/dev/null 2>&1 || true
  docker run -d --name ergon-mssql-test -e ACCEPT_EULA=Y -e 'MSSQL_SA_PASSWORD=Secretpass!2026' -p 127.0.0.1:54397:1433 mcr.microsoft.com/mssql/server:2022-latest >/dev/null
  Q() { docker exec ergon-mssql-test /opt/mssql-tools18/bin/sqlcmd -C -S localhost -U sa -P 'Secretpass!2026' "$@" >/dev/null; }
  for _ in $(seq 60); do Q -Q "select 1" 2>/dev/null && break; sleep 3; done
  Q -Q "CREATE DATABASE oldco"
  Q -d oldco -Q "CREATE TABLE jobs(id int, customer nvarchar(100), total decimal(10,2), done bit, created date, logo varbinary(10)); INSERT INTO jobs VALUES (1,N'Hartford Schools',1200.50,1,'2019-03-04',0x0102),(2,N'Acme',87,0,NULL,NULL);"
  Q -d oldco -Q "CREATE TABLE notes(id int, text nvarchar(max)); INSERT INTO notes VALUES (1,N'comma, and \"quote\"'+CHAR(10)+N'newline'),(2,N'Bleacher set for café');"
  Q -d oldco -Q "CREATE SCHEMA sales"
  Q -d oldco -Q "CREATE TABLE sales.orders(id int, ref nvarchar(20)); INSERT INTO sales.orders VALUES (1,'PO-9')"
  export ERGON_TEST_MSSQL_URL='server=tcp:127.0.0.1,54397;user=sa;password=Secretpass!2026;database=oldco;TrustServerCertificate=true'
fi
cargo test --test import_databases -- --nocapture "$@"
