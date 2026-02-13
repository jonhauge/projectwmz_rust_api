# Project WMZ Rust API – samlet spec (merged)

---

## Indholdsfortegnelse

* [Projekt struktur](#projekt-struktur)
* [Runtime og “100% async”](#runtime-og-100-async)
* [Authentication (FoxIDs / OAuth2 / OIDC)](#authentication-foxids--oauth2--oidc)
* [Database (Postgres)](#database-postgres)
* [Database schema](#database-schema)
* [Sessions og devices (Postgres)](#sessions-og-devices-postgres)
* [API Endpoints (externals er DB-fri)](#api-endpoints-externals-er-db-fri)
* [SSE](#sse)
* [WebSocket](#websocket)
* [Asynchronous Task Processing](#asynchronous-task-processing)
* [Abuse protection: in-memory IP reputation (DB-fri)](#abuse-protection-in-memory-ip-reputation-db-fri)
* [Performance: last_seen](#performance-last_seen)
* [Rust dependencies (entydigt valg)](#rust-dependencies-entydigt-valg)
* [Rust: modulstruktur (anbefalet)](#rust-modulstruktur-anbefalet)
* [Bilag A: SQL DDL (CREATE TABLE)](#bilag-a-sql-ddl-create-table)
* [Tidsstempel-politik (entydigt valg)](#tidsstempel-politik-entydigt-valg)

---

Dette projekt er et rent API skrevet i Rust. API’et skal være **100% async** og primært bruge **SSE og WebSocket** til status/updates. Der skal være et minimum af klassisk REST/CRUD.

---

## Projekt struktur

* Der skal være git i denne mappe.
* Der skal oprettes et Rust project ved navn `` i roden af denne mappe.
* Der skal oprettes en `` mappe i roden.

---

## Runtime og “100% async”

* Runtime: **Tokio**.
* Web framework: **Axum**.
* Alle handlers skal være async. Redirect endpoints (OIDC callback) er også async, men deres respons er redirects/cookies.

---

## Authentication (FoxIDs / OAuth2 / OIDC)

### Princip

* API’et gemmer **ikke brugernavn/password**.
* Login sker via **FoxIDs** (OIDC Authorization Code + PKCE).
* Systemet har en **egen session- og device-model** i Postgres til:

  * device binding
  * revocation (log ud pr. session/device/alle)
  * audit og sikkerhedspolitikker
  * knytning af SSE/WS connections til session

### Session issuance (entydige valg)

Session-type afgøres af endpoint-kontrakten (ikke User-Agent):

#### Web browser: cookie-session (redirect-baseret)

* Web session udstedes **kun** via OIDC redirect callback.
* Response sætter:

  * `Set-Cookie: sid=<session_id>; Secure; HttpOnly; SameSite=Lax; Path=/`
* Cookie indeholder **kun** `session_id` (UUID). Ingen session-token i body/headers.

#### Native apps (iOS/Android/Windows exe): header-session (JSON-baseret)

* Native session udstedes **kun** via JSON endpoint.
* Response returnerer:

  * `{ "session_token": "...", "expires_utc": "..." }`
* Klienten sender derefter:

  * `Authorization: Session <session_token>`
* Token opbevares i OS secure storage (Keychain/Keystore/DPAPI).
* DB gemmer **kun hash** af `session_token`.

#### Prioritet når begge findes

* Hvis request indeholder både cookie og `Authorization`, så **vinder **************``.

### Token validation

* Der udføres **ingen on-the-fly OAuth/JWT-validering** på eksterne endpoints.
* Eksterne endpoints må ikke lave DB-opslag; session/authorization valideres af workeren.

---

## Database (Postgres)

### Postgres support

API’et skal kunne håndtere Postgres.

### Localhost Database Check + fallback

Ved startup:

1. Tjek om der findes en lokal Postgres på standard port med:

   * user: `postgres`
   * password: `postgres`
2. Hvis ikke, tjek environment variabel:

   * `WmzDbConnectionString`
3. Hvis forbindelsen lykkes:

   * opret connection pool
   * kør migrations
4. Hvis ingen DB er tilgængelig:

   * log en advarsel
   * API’et kører stadig, men funktioner der kræver DB (worker-validering, persistering, session-state) kan ikke fuldføres.

### Database connection pool

* Der anvendes **sqlx** connection pool (Postgres).

---

## Database schema

### Fælles base for ALLE tabeller

Alle tabeller i `root` schema skal have følgende base-kolonner:

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`

Disse to kolonner er obligatoriske for alle tabeller uanset funktion.

### ID vs GUID (entydig regel)

* `id BIGINT` anvendes **kun internt** i databasen som primærnøgle og til foreign key relationer mellem tabeller.
* `guid UUID` anvendes **altid udadtil** i API-responses, events, SSE, WebSocket og logs.
* Eksterne klienter må aldrig eksponeres for interne `id` værdier.
* Alle referencer i request/response payloads skal bruge `guid`, aldrig `id`.

Dette sikrer intern performance (BIGINT FK) og ekstern stabil identitet (UUID).

---

### Root schema

* Rust opretter et schema ved navn ``, hvis det ikke findes.
* Alle tabeller ligger i `root`.

---

### Database Design (DDL) – grundlæggende tasktyper

Systemet skal understøtte en række grundlæggende database-design tasktyper. Disse tasks repræsenterer ændringer i Postgres’ objekter (DDL). Task-processing følger den generelle pipeline (ingress -> channel -> worker). Selve DDL eksekvering må kun ske via kontrollerede mechanisms (whitelist + parameter binding + ingen dynamic SQL i Rust).

Følgende task-kategorier skal understøttes:

* Opret/rediger Postgres schema
* Opret/rediger tabel
* Opret/rediger kolonne i tabel
* Opret/rediger function eller stored procedure

> Note: “rediger” betyder i praksis **idempotente migrations** eller kontrollerede ALTER-operationer, afhængigt af implementering.

---

### Service tabeller (metadata) for Postgres objekter

Til hver Postgres objecttype skal der findes en tilhørende **service tabel** til “bonus felter” (metadata), som ikke gemmes i Postgres’ systemkataloger.

**Fælles krav for alle service tabeller**

* Basekolonner (`id`, `guid`) jf. base-reglen
* Referencefelter til Postgres objektets navn(e)
* Bonusfelter:

  * `title`
  * `description`

#### `root.service_schema`

Metadata for schema.

* `id BIGINT ...`
* `guid UUID ...`
* `schema_name text NOT NULL UNIQUE`
* `title text NULL`
* `description text NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

#### `root.service_table`

Metadata for tabel.

* `id BIGINT ...`
* `guid UUID ...`
* `schema_name text NOT NULL`
* `table_name text NOT NULL`
* `title text NULL`
* `description text NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

Constraint:

* `UNIQUE (schema_name, table_name)`

#### `root.service_column`

Metadata for kolonne.

Standardkolonner:

* `id BIGINT ...`
* `guid UUID ...`
* `schema_name text NOT NULL`
* `table_name text NOT NULL`
* `column_name text NOT NULL`
* `title text NULL`
* `description text NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

Yderligere kolonner:

* `regexp_validation text NULL` *(regex pattern)*
* `validation_text text NULL` *(tekst der forklarer valideringen til UI/clients)*
* `extended_datatype_id BIGINT NULL REFERENCES root.service_datatype(id)`

Constraint:

* `UNIQUE (schema_name, table_name, column_name)`

#### `root.service_function`

Metadata for function / stored procedure.

* `id BIGINT ...`
* `guid UUID ...`
* `schema_name text NOT NULL`
* `function_name text NOT NULL`
* `signature text NULL` *(valgfrit: parameter/signaturstreng til entydig identifikation)*
* `title text NULL`
* `description text NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

Constraint:

* `UNIQUE (schema_name, function_name, COALESCE(signature,''))`

#### `root.service_datatype`

Katalog for udvidede datatyper (UI/metadata), som kan refereres fra `service_column`.

* `id BIGINT ...`
* `guid UUID ...`
* `name text NOT NULL UNIQUE` *(fx "Email", "Phone", "Currency")*
* `pg_type text NULL` *(valgfrit: mapping til Postgres type, fx "text", "numeric")*
* `title text NULL`
* `description text NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

---

### Task (`root.task`) tabel

Formål: persistere indsendte opgaver.

Kolonner:

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`
* `payload JSONB NOT NULL`
* `payload_type VARCHAR(255) NOT NULL`
* `request_details JSONB NOT NULL`
* `status VARCHAR(50) NOT NULL`
* `result JSONB NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

---

### Users og identiteter (ingen passwords)

Den tidligere idé om `user.username/password_hash` fjernes. I stedet bruges følgende:

Den tidligere idé om `user.username/password_hash` fjernes. I stedet bruges følgende:

Den tidligere idé om `user.username/password_hash` fjernes. I stedet bruges følgende:

#### `root.users`

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`
* `status text NOT NULL`
* `primary_email text NULL`
* `display_name text NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`
* `last_login_utc timestamptz NULL``

#### `root.external_identities`

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`
* `user_id BIGINT NOT NULL REFERENCES root.users(id) ON DELETE CASCADE`
* `issuer text NOT NULL`
* `subject text NOT NULL`
* `provider text NOT NULL`
* `email text NULL`
* `email_verified bool NOT NULL DEFAULT false`
* `created_utc timestamptz NOT NULL DEFAULT now()`

Constraint:

* `UNIQUE (issuer, subject)``

---

## Sessions og devices (Postgres)

### Device binding

* Web: device key udstedes som **HttpOnly cookie** eller holdes server-side; der bruges ikke browser fingerprint.
* Native: device key lagres i secure storage.

Device key hashes:

* `device_key_hash = HMAC_SHA256(DEVICE_PEPPER, device_key)`

### `root.devices`

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`
* `user_id BIGINT NOT NULL REFERENCES root.users(id) ON DELETE CASCADE`
* `device_key_hash bytea NOT NULL`
* `device_type text NOT NULL`
* `display_name text NULL`
* `first_ip inet NULL`
* `last_ip inet NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `last_seen_utc timestamptz NOT NULL DEFAULT now()`
* `revoked_utc timestamptz NULL`
* `revoked_reason text NULL`
* `metadata jsonb NOT NULL DEFAULT '{}'::jsonb`

Constraints/Index:

* `UNIQUE (user_id, device_key_hash)`
* `INDEX (user_id)`
* `INDEX (revoked_utc)`

Semantik:

* En device kan have flere sessions over tid.
* Hvis en device revokes (`revoked_utc` sættes), må nye sessions ikke oprettes for den device.
* Worker må afvise tasks hvis device er revoket, selv hvis session endnu ikke er udløbet.
* `last_seen_utc` opdateres rate-limited i workeren ved succesfuld session-validering. `

### `root.sessions`

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`
* `user_id BIGINT NOT NULL REFERENCES root.users(id) ON DELETE CASCADE`
* `device_id BIGINT NOT NULL REFERENCES root.devices(id) ON DELETE CASCADE`
* `session_secret_hash bytea NOT NULL`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `last_seen_utc timestamptz NOT NULL DEFAULT now()`
* `expires_utc timestamptz NOT NULL`
* `revoked_utc timestamptz NULL`
* `logout_reason text NULL`
* `ip_first inet NULL`
* `ip_last inet NULL`
* `ua_hash bytea NULL`
* `risk_score int NOT NULL DEFAULT 0`
* `auth_context jsonb NOT NULL DEFAULT '{}'::jsonb`

Index:

* `INDEX (user_id, revoked_utc, expires_utc)`
* `INDEX (device_id)`
* Partial index for aktive sessions:

  * `CREATE INDEX idx_sessions_active ON root.sessions(user_id) WHERE revoked_utc IS NULL AND expires_utc > now();`

### Optional: `root.session_connections`

Til tracking af aktive SSE/WS forbindelser (observability/admin kill).

---

## API Endpoints (externals er DB-fri)

### Regel

* **Endpoints som tilgås udefra har aldrig direkte forbindelse til database eller andre services.**
* De må:

  * validere input let (body size, presence-checks)
  * logge request metadata
  * enqueue arbejde til worker/channel

### Authentication endpoints

* `GET /auth/login` (redirect til FoxIDs)
* `GET /auth/callback` (redirect tilbage, sætter web cookie `sid`)
* `POST /auth/native/session` (udsteder `session_token` i JSON)

> Selve valideringen af sessioner for task-processing sker i workeren.

---

## SSE

### `POST /sse`

* Opretter en ny opgave og enqueue’r den til asynkron behandling.
* Endpointet opretter et `WmzTask` objekt og udfylder:

  * unikt random `guid`
  * request payload
  * payload type
  * request detaljer (headers, query params, remote ip, osv.)
  * session-bærer (cookie `sid` eller `Authorization` header), kun til logging/worker-validering

**Cookie policy (web):**

* Hvis web-session cookie ikke findes, sættes den **kun** via `/auth/callback`.
* `/sse` sætter ikke auth cookies.

Response:

* `202 Accepted` (ingen body kræves)

### `GET /sse`

* Klienten kan lytte for realtime status.
* SSE stream knyttes til en session (cookie eller header), men uden DB-validering i endpoint.

---

## WebSocket

* `GET /ws`
* Klienten forbinder og modtager realtime updates.
* WS connection knyttes til en session-bærer og kan lukkes ved revoke.

---

## Asynchronous Task Processing

### TaskType routing

Worker skal kunne håndtere visse task-typer internt (builtin). Alle øvrige task-typer slås op i en `root.task_type` tabel, som bestemmer hvilken destination opgaven skal sendes til.

#### `root.task_type`

Alle tabeller følger base-reglen (id BIGINT + guid UUID).

Kolonner:

* `id BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY`
* `guid UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()`
* `name text NOT NULL UNIQUE`
* `destination_type text NOT NULL`
* `destination_config jsonb NOT NULL`
* `enabled bool NOT NULL DEFAULT true`
* `created_utc timestamptz NOT NULL DEFAULT now()`
* `updated_utc timestamptz NOT NULL DEFAULT now()`

#### DestinationType (entydigt valg)

Følgende destinationer understøttes:

* `builtin` – håndteres direkte i worker-kode
* `http_webhook` – POST til ekstern HTTP endpoint
* `broker_subject` – publicer til message broker (fx NATS subject)
* `database_function` – eksekver en Postgres function eller stored procedure

Der understøttes ingen andre destinationstyper i første version.

---

### database_function destination (begrænset og kontrolleret)

`database_function` må kun referere til:

* En eksisterende Postgres function eller stored procedure
* Ingen fri SQL
* Ingen dynamisk SQL

`destination_config` struktur:

```
{
  "schema": "root",
  "function_name": "process_task",
  "parameter_mapping": {
    "p_task_guid": "$.guid",
    "p_payload": "$.payload"
  },
  "transactional": true,
  "timeout_ms": 5000
}
```

#### Eksekveringsregler

Worker skal:

1. Validere at `schema` og `function_name` findes i databasen.

2. Kun tillade kald i whitelisted schemas (fx `root`).

3. Kalde function via parameter binding:

   `SELECT root.process_task($1, $2);`

4. Aldrig interpolere SQL dynamisk.

5. Eksekvere i transaction hvis `transactional = true`.

#### Postgres bruger-model (entydigt valg – lige nu)

* Der anvendes **én** Postgres-bruger i første version.
* Sikkerhed håndhæves primært i Rust (routing + whitelisting + parameter binding).
* DB kører kun på betroet netværk (ingen offentlig adgang), og credentials roteres ved deployment.

Dette sikrer at SQL-destinationen er kontrolleret og ikke åbner for arbitrær query execution.

---

### WmzTaskChannel

* Channel-lignende struktur (C# Channel analog) til at sende `WmzTask` til worker.
* Implementeres med `tokio::sync::mpsc`.

### Worker

* Kører løbende og:

  1. tager tasks fra channel
  2. validerer session via DB (hvis DB er tilgængelig)
  3. hvis invalid -> drop + rapportér failure
  4. hvis valid -> process task + persist status/result i `root.task`
  5. opdaterer `sessions.last_seen_utc` rate-limited

---

## Abuse protection: in-memory IP reputation (DB-fri)

`/sse` (POST) og andre task-ingress endpoints må ikke slå op i DB. Systemet beskytter stabilitet med en **in-memory IP reputation** der kan rate-limite og midlertidigt blockliste IP-adresser baseret på volumen og valideringsfejl (rapporteret af workeren).

### Datastruktur

En concurrent map keyed på `ip` med følgende state:

* `window_start` (unix seconds)
* `tasks_total_in_window` (u32)
* `tasks_failed_validation_in_window` (u32)
* `blocked_until` (unix seconds, optional)
* `last_seen` (unix seconds)

**Eviction/TTL:** entries fjernes efter **6 timer** uden aktivitet.

### Ingress beslutningslogik (uden DB)

Når en request modtages:

1. Hvis `blocked_until > now()` -> afvis med **403**.
2. Hvis `tasks_total_in_window` overstiger threshold -> afvis med **429**.
3. Kræv session-bærer (cookie `sid` eller `Authorization: Session ...`). Hvis ikke -> **401**.
4. Ellers enqueue og returnér **202**.

**Body limits:** afvis over fast max-size (fx 256KB) med **413**.

### Worker feedback loop

Workeren rapporterer:

* `validation_failed(ip)` ved invalid session
* `validation_ok(ip)` ved valid session (optional decay)

### Blocking policy (entydigt valg)

* Window: **5 minutter** (fixed)
* Hard block hvis:

  * `failed >= 20`, eller
  * `total >= 10` og `failed_ratio >= 0.80`
* Block duration (backoff): 1m, 5m, 30m, 2h (cap)
* Decay: ved `validation_ok` reduceres `failed` med 1 (min 0)

### Statuskoder

* **401** mangler session-bærer
* **403** blocklistet IP
* **413** payload for stor
* **429** rate limit
* **202** accepteret

---

## Performance: last_seen

* `last_seen_utc` opdateres **kun i workeren** efter vellykket DB-validering.
* Rate-limit DB writes: opdater kun hvis `now - last_seen_utc > 60s`.

---

## Rust dependencies (entydigt valg)

Følgende crates er obligatoriske i denne arkitektur. Der anvendes ingen alternativer.

### Runtime og web

* `tokio`
* `axum`
* `tower-http`

### Database

* `sqlx` (Postgres feature)
* `uuid`
* `time`

### Kryptografi og token-håndtering

* `rand`
* `hmac`
* `sha2`
* `secrecy`

### Cookies

* `tower-cookies`

### Realtime (SSE/WS)

* `axum` (indbygget SSE og WebSocket support)
* `tokio::sync::broadcast`
* `dashmap`

### Observability

* `tracing`
* `tracing-subscriber`

---

## Rust: modulstruktur (anbefalet)

```
src/
  app.rs                 // router + layers
  config.rs              // env/config
  db/mod.rs              // PgPool + migrations
  auth/
    session_extractor.rs // cookie/header parsing (ingen DB)
    tokens.rs            // token generation + HMAC
    device.rs            // device key handling + hashing
  sessions/
    repo.rs              // sqlx queries (worker side)
    service.rs           // create/revoke/last_seen (worker side)
    gc.rs                // cleanup expired sessions
  tasks/
    model.rs             // WmzTask
    channel.rs           // WmzTaskChannel
    worker.rs            // background worker
  stream/
    sse.rs
    ws.rs
    registry.rs          // active connections + broadcast
  abuse/
    ip_reputation.rs     // in-memory counters + blocklist
  audit/
    repo.rs
```

---

## Bilag A: SQL DDL (CREATE TABLE)

Nedenstående er et samlet SQL-bilag til at oprette alle `root` tabeller. Bilaget bruger interne links, så du kan klikke rundt i dokumentet.

### Indholdsfortegn

### else

* [Prereqs](#prereqs)
* [root.users](#rootusers)
* [root.external_identities](#rootexternal_identities)
* [root.devices](#rootdevices)
* [root.sessions](#rootsessions)
* [root.session_connections](#rootsession_connections)
* [root.task](#roottask)
* [root.task_type](#roottask_type)
* [root.service_schema](#rootservice_schema)
* [root.service_table](#rootservice_table)
* [root.service_column](#rootservice_column)
* [root.service_function](#rootservice_function)
* [root.service_datatype](#rootservice_datatype)

### Prereqs

```sql
-- Required for gen_random_uuid()
CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- Root schema
CREATE SCHEMA IF NOT EXISTS root;
```

### root.users

```sql
CREATE TABLE IF NOT EXISTS root.users (
  id            BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid          UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  status        TEXT   NOT NULL,
  primary_email TEXT   NULL,
  display_name  TEXT   NULL,

  created_utc    TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc    TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_login_utc TIMESTAMPTZ NULL
);

CREATE INDEX IF NOT EXISTS idx_users_status ON root.users(status);
```

### root.external_identities

```sql
CREATE TABLE IF NOT EXISTS root.external_identities (
  id             BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid           UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  user_id        BIGINT NOT NULL REFERENCES root.users(id) ON DELETE CASCADE,
  issuer         TEXT   NOT NULL,
  subject        TEXT   NOT NULL,
  provider       TEXT   NOT NULL,
  email          TEXT   NULL,
  email_verified BOOLEAN NOT NULL DEFAULT false,

  created_utc     TIMESTAMPTZ NOT NULL DEFAULT now(),

  CONSTRAINT uq_external_identities_iss_sub UNIQUE (issuer, subject)
);

CREATE INDEX IF NOT EXISTS idx_external_identities_user_id ON root.external_identities(user_id);
```

### root.devices

```sql
CREATE TABLE IF NOT EXISTS root.devices (
  id             BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid           UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  user_id        BIGINT NOT NULL REFERENCES root.users(id) ON DELETE CASCADE,
  device_key_hash BYTEA NOT NULL,
  device_type    TEXT   NOT NULL,
  display_name   TEXT   NULL,

  first_ip       INET   NULL,
  last_ip        INET   NULL,

  created_utc     TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_seen_utc   TIMESTAMPTZ NOT NULL DEFAULT now(),

  revoked_utc     TIMESTAMPTZ NULL,
  revoked_reason TEXT NULL,

  metadata       JSONB NOT NULL DEFAULT '{}'::jsonb,

  CONSTRAINT uq_devices_user_devicekey UNIQUE (user_id, device_key_hash)
);

CREATE INDEX IF NOT EXISTS idx_devices_user_id ON root.devices(user_id);
CREATE INDEX IF NOT EXISTS idx_devices_revoked_utc ON root.devices(revoked_utc);
CREATE INDEX IF NOT EXISTS idx_devices_active ON root.devices(user_id) WHERE revoked_utc IS NULL;
```

### root.sessions

```sql
CREATE TABLE IF NOT EXISTS root.sessions (
  id                BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid              UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  user_id           BIGINT NOT NULL REFERENCES root.users(id) ON DELETE CASCADE,
  device_id         BIGINT NOT NULL REFERENCES root.devices(id) ON DELETE CASCADE,

  session_secret_hash BYTEA NOT NULL,

  created_utc        TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_seen_utc      TIMESTAMPTZ NOT NULL DEFAULT now(),
  expires_utc        TIMESTAMPTZ NOT NULL,

  revoked_utc        TIMESTAMPTZ NULL,
  logout_reason     TEXT NULL,

  ip_first          INET NULL,
  ip_last           INET NULL,
  ua_hash           BYTEA NULL,

  risk_score        INT NOT NULL DEFAULT 0,
  auth_context      JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX IF NOT EXISTS idx_sessions_user_revoked_expires ON root.sessions(user_id, revoked_utc, expires_utc);
CREATE INDEX IF NOT EXISTS idx_sessions_device_id ON root.sessions(device_id);
CREATE INDEX IF NOT EXISTS idx_sessions_active ON root.sessions(user_id) WHERE revoked_utc IS NULL AND expires_utc > now();
```

### root.session_connections

```sql
CREATE TABLE IF NOT EXISTS root.session_connections (
  id              BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid            UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  session_id      BIGINT NOT NULL REFERENCES root.sessions(id) ON DELETE CASCADE,

  type            TEXT   NOT NULL, -- 'ws' or 'sse'
  connected_utc    TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_ping_utc    TIMESTAMPTZ NOT NULL DEFAULT now(),
  disconnected_utc TIMESTAMPTZ NULL,
  remote_ip       INET NULL
);

CREATE INDEX IF NOT EXISTS idx_session_connections_session_disconnected ON root.session_connections(session_id, disconnected_utc);
CREATE INDEX IF NOT EXISTS idx_session_connections_active ON root.session_connections(session_id) WHERE disconnected_utc IS NULL;
```

### root.task

```sql
CREATE TABLE IF NOT EXISTS root.task (
  id              BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid            UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  payload         JSONB  NOT NULL,
  payload_type    VARCHAR(255) NOT NULL,
  request_details JSONB  NOT NULL,

  status          VARCHAR(50) NOT NULL,
  result          JSONB NULL,

  created_utc      TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_task_status_created ON root.task(status, created_utc);
CREATE INDEX IF NOT EXISTS idx_task_payload_type_created ON root.task(payload_type, created_utc);
```

### root.task_type

```sql
CREATE TABLE IF NOT EXISTS root.task_type (
  id               BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid             UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  name             TEXT   NOT NULL UNIQUE,
  destination_type TEXT   NOT NULL,
  destination_config JSONB NOT NULL,
  enabled          BOOLEAN NOT NULL DEFAULT true,

  created_utc       TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_task_type_enabled ON root.task_type(enabled);
```

### root.service_schema

```sql
CREATE TABLE IF NOT EXISTS root.service_schema (
  id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid        UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  schema_name TEXT   NOT NULL UNIQUE,

  title       TEXT NULL,
  description TEXT NULL,

  created_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc  TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

### root.service_table

```sql
CREATE TABLE IF NOT EXISTS root.service_table (
  id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid        UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  schema_name TEXT   NOT NULL,
  table_name  TEXT   NOT NULL,

  title       TEXT NULL,
  description TEXT NULL,

  created_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),

  CONSTRAINT uq_service_table UNIQUE (schema_name, table_name)
);

CREATE INDEX IF NOT EXISTS idx_service_table_schema ON root.service_table(schema_name);
```

### root.service_datatype

```sql
CREATE TABLE IF NOT EXISTS root.service_datatype (
  id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid        UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  name        TEXT   NOT NULL UNIQUE,
  pg_type     TEXT   NULL,

  title       TEXT NULL,
  description TEXT NULL,

  created_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc  TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

### root.service_column

```sql
CREATE TABLE IF NOT EXISTS root.service_column (
  id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid        UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  schema_name TEXT   NOT NULL,
  table_name  TEXT   NOT NULL,
  column_name TEXT   NOT NULL,

  title       TEXT NULL,
  description TEXT NULL,

  regexp_validation TEXT NULL,
  validation_text   TEXT NULL,
  extended_datatype_id BIGINT NULL REFERENCES root.service_datatype(id),

  created_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),

  CONSTRAINT uq_service_column UNIQUE (schema_name, table_name, column_name)
);

CREATE INDEX IF NOT EXISTS idx_service_column_schema_table ON root.service_column(schema_name, table_name);
CREATE INDEX IF NOT EXISTS idx_service_column_ext_datatype ON root.service_column(extended_datatype_id);
```

### root.service_function

```sql
CREATE TABLE IF NOT EXISTS root.service_function (
  id            BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid          UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  schema_name   TEXT   NOT NULL,
  function_name TEXT   NOT NULL,
  signature     TEXT   NOT NULL DEFAULT '',

  title         TEXT NULL,
  description   TEXT NULL,

  created_utc    TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc    TIMESTAMPTZ NOT NULL DEFAULT now(),

  CONSTRAINT uq_service_function UNIQUE (schema_name, function_name, signature)
);

CREATE INDEX IF NOT EXISTS idx_service_function_schema_name ON root.service_function(schema_name);
```

---

## Tidsstempel-politik (entydigt valg)

* Alle tidsfelter navngives med suffix ``.
* Alle tidsfelter lagres som ``** i ren UTC**.
* API returnerer altid UTC.
* Konvertering til lokal tid er klientens ansvar.
* Der lagres aldrig lokal tid i databasen.
