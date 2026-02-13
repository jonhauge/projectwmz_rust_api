# Session- og device-håndtering (FoxIDs + Postgres)

Denne sektion beskriver, hvordan systemet håndterer **sessions** og **enheder** (devices) i databasen, samt hvordan web-browsere vs. native apps autentificerer requests. Fokus er på høj sikkerhed, revocation, og stabil drift for **async** endpoints (SSE/WebSocket).

## Mål

* Ingen lokale passwords (auth sker via FoxIDs/OIDC).
* Systemet har **egen sessionmodel** for:

  * device binding (browser/telefon/desktop-installation)
  * revocation (log ud fra én enhed/alle enheder)
  * audit + sikkerhedspolitikker (MFA/step-up, anomalier)
  * live forbindelser (SSE/WS) knyttet til session

## Klienttyper og session-bærere

### Web browser (anbefalet: cookie-baseret session)

* Server udsteder en **Secure + HttpOnly cookie** (session-cookie).
* Cookie reducerer risiko for token-eksfiltration via XSS, fordi JavaScript ikke kan læse HttpOnly.
* CSRF håndteres via SameSite + evt. CSRF-token for state-changing requests.

**Cookie-krav (web):**

* `Secure` (kun over HTTPS)
* `HttpOnly`
* `SameSite=Lax` (typisk) eller `Strict` hvor muligt
* Kort TTL (fx 8-24 timer) + server-side revocation

**Transport:**

* Browser sender cookie automatisk til samme origin.
* SSE/WS autentificeres via cookie i handshake/connection.

### Native apps (iOS/Android/Windows exe) (anbefalet: header-baseret, opaque session token)

* Native klienter bør **ikke** være afhængige af cookies.
* I stedet bruger de et **opaque session token** sendt i en header pr. request.

**Header-krav (native):**

* `Authorization: Session <opaque_token>` (eller `Bearer <opaque_token>` hvis du standardiserer)
* Token opbevares i secure storage:

  * iOS: Keychain
  * Android: Keystore
  * Windows: DPAPI / OS credential vault

**Hvorfor ikke cookies i native?**

* Cookie-håndtering varierer mellem platforme, webviews og HTTP-stacks.
* Header-baseret token giver mere entydig kontrol og lettere rotation/revocation pr. device.

> Note: “Headers er bedre når det ikke er en browser” – ja, fordi native apps typisk har fuld kontrol over request pipeline, og token kan opbevares i OS secure storage.

## Session issuance (entydige valg)

Systemet understøtter både web-browsere og native apps. **Session-typen afgøres af endpoint-kontrakten** (ikke af User-Agent).

### Web browser: cookie-session (redirect-baseret)

* Web session udstedes **kun** via OIDC redirect callback.
* Response sætter:

  * `Set-Cookie: sid=<session_id>; Secure; HttpOnly; SameSite=Lax; Path=/`
* Cookie indeholder **kun** `session_id` (UUID). Ingen session-token i body/headers.

**Efterfølgende requests (inkl. SSE/WS):**

* Browser autentificerer via cookie `sid`.

### Native apps (iOS/Android/Windows exe): header-session (JSON-baseret)

* Native session udstedes **kun** via JSON endpoint (ingen cookies).
* Response returnerer:

  * `{ "session_token": "...", "expires_at": "..." }`
* Klienten sender derefter:

  * `Authorization: Session <session_token>`
* Token opbevares i OS secure storage (Keychain/Keystore/DPAPI).
* DB gemmer **kun hash** af `session_token`.

### Prioritet når begge findes

* Hvis request indeholder både cookie og `Authorization`, så **vinder `Authorization`**.

## Session token strategi

Systemet understøtter to session-former:

1. **Web session (cookie)**

* Cookie indeholder **kun session-id** (UUID), ikke hemmeligheder.
* Server validerer session i DB.

2. **Native session (opaque token)**

* Klienten får et random, høj-entropi **session token** (32–64 bytes).
* DB gemmer **kun en hash** af tokenet.

### Hashing af session token

* Brug HMAC-SHA256 med server-side hemmelig `SESSION_PEPPER`.
* Token = høj entropi, så HMAC er typisk tilstrækkeligt og hurtigt.

**Pseudo:**

* `token_hash = HMAC_SHA256(SESSION_PEPPER, token)`

## Device binding

### Device key

Hver device identificeres ved en stabil, random device key.

* Web: server udsteder en **device-cookie** (HttpOnly) eller gemmer device key server-side og udsteder en reference.
* Native: device key gemmes i Keychain/Keystore/DPAPI.

**Aldrig** brug browser fingerprint som primær device-identitet.

### Device key hashing

* `device_key_hash = HMAC_SHA256(DEVICE_PEPPER, device_key)`
* Unik constraint pr. bruger: `(user_id, device_key_hash)`

## Database (Postgres)

### Tabel: `devices`

En logisk device (browser/telefon/desktop-installation).

**Kolonner**

* `id uuid PRIMARY KEY`
* `user_id uuid NOT NULL`
* `device_key_hash bytea NOT NULL`
* `device_type text NOT NULL`

  * fx `web`, `ios`, `android`, `windows`
* `display_name text NULL`
* `created_at timestamptz NOT NULL`
* `last_seen_at timestamptz NOT NULL`
* `revoked_at timestamptz NULL`
* `metadata jsonb NOT NULL DEFAULT '{}'::jsonb`

**Constraints/Index**

* `UNIQUE (user_id, device_key_hash)`
* `INDEX (user_id)`
* `INDEX (last_seen_at)`

### Tabel: `sessions`

En login-instans knyttet til en device.

**Kolonner**

* `id uuid PRIMARY KEY`
* `user_id uuid NOT NULL`
* `device_id uuid NOT NULL REFERENCES devices(id)`
* `session_secret_hash bytea NOT NULL`

  * web: hash af server-side secret eller et session nonce
  * native: hash af opaque session token
* `created_at timestamptz NOT NULL`
* `last_seen_at timestamptz NOT NULL`
* `expires_at timestamptz NOT NULL`
* `revoked_at timestamptz NULL`
* `logout_reason text NULL`

  * fx `user`, `admin`, `risk`, `token_reuse`
* `ip_first inet NULL`
* `ip_last inet NULL`
* `ua_hash bytea NULL`
* `risk_score int NOT NULL DEFAULT 0`
* `auth_context jsonb NOT NULL DEFAULT '{}'::jsonb`

  * fx `{ "acr": "...", "amr": ["mfa"], "auth_time": 123 }`

**Index**

* `INDEX (user_id, revoked_at, expires_at)`
* `INDEX (device_id)`
* Partial index for aktive sessions:

  * `CREATE INDEX ... ON sessions(user_id) WHERE revoked_at IS NULL AND expires_at > now();`

### Tabel: `session_connections` (valgfri)

Bruges til at tracke aktive SSE/WS forbindelser for observability og admin kill.

**Kolonner**

* `id uuid PRIMARY KEY`
* `session_id uuid NOT NULL REFERENCES sessions(id)`
* `type text NOT NULL`

  * `ws` eller `sse`
* `connected_at timestamptz NOT NULL`
* `last_ping_at timestamptz NOT NULL`
* `disconnected_at timestamptz NULL`
* `remote_ip inet NULL`

**Index**

* `INDEX (session_id, disconnected_at)`
* Partial index for aktive:

  * `CREATE INDEX ... ON session_connections(session_id) WHERE disconnected_at IS NULL;`

### Tabel: `refresh_tokens` (valgfri, hvis long-lived login/refresh)

Hvis systemet holder refresh tokens (typisk BFF), gemmes de hashed og roteres.

**Kolonner**

* `id uuid PRIMARY KEY`
* `session_id uuid NOT NULL REFERENCES sessions(id)`
* `token_hash bytea NOT NULL UNIQUE`
* `created_at timestamptz NOT NULL`
* `expires_at timestamptz NOT NULL`
* `revoked_at timestamptz NULL`
* `rotated_from_id uuid NULL REFERENCES refresh_tokens(id)`
* `reuse_detected_at timestamptz NULL`

## Flows

### Login (OIDC callback – redirect)

1. Validér OIDC callback (state/nonce).
2. Find/opropret device via `device_key_hash`.
3. Opret session:

   * web: udsted cookie med `sid=<session_id>`
   * native: udsted `session_token` én gang + gem kun hash i DB
4. Sæt `expires_at` og init `last_seen_at`.

### Auth på requests (alle endpoints inkl. SSE/WS)

* Extract credentials:

  * web: cookie `sid`
  * native: header `Authorization: Session <token>`
* Slå session op i DB og valider:

  * `revoked_at IS NULL`
  * `expires_at > now()`
* Opdater `last_seen_at` rate-limited (se Performance).

### Logout / revoke

* Revoke én session: sæt `revoked_at`, `logout_reason`.
* Revoke alle sessions for en device: revoke alle sessions hvor `device_id = ...`.
* Revoke alle sessions for en user: revoke alle sessions hvor `user_id = ...`.
* Luk aktive SSE/WS forbindelser for revoked sessions (in-memory registry + evt. `session_connections`).

## SSE/WS autentificering

### SSE

* Endpoint fx `GET /stream`.
* Auth: session lookup før stream start.
* Heartbeats: send ping events periodisk.
* Ved revoke: server sender `logout` event og lukker stream.

### WebSocket

* Endpoint fx `GET /ws`.
* Auth i upgrade handler (cookie for web, header for native).
* Ping/pong + last_seen.
* Ved revoke: server lukker socket.

## Abuse protection: in-memory IP reputation (DB-fri)

`/tasks` må ikke slå op i databasen. Systemet beskytter stabilitet med en **in-memory IP reputation** der kan rate-limite og midlertidigt blockliste IP-adresser baseret på volumen og valideringsfejl (rapporteret af workeren).

### Datastruktur

En concurrent map keyed på `ip` med følgende state:

* `window_start` (unix seconds)
* `tasks_total_in_window` (u32)
* `tasks_failed_validation_in_window` (u32) *(opdateres via worker feedback)*
* `blocked_until` (unix seconds, optional)
* `last_seen` (unix seconds)

**Eviction/TTL:** entries fjernes efter **6 timer** uden aktivitet.

### `/tasks` beslutningslogik (uden DB)

Når en request modtages:

1. Hvis `blocked_until > now()` -> afvis med **403** (hard block).
2. Hvis `tasks_total_in_window` overstiger threshold -> afvis med **429** (rate limit).
3. Kræv at request indeholder en session-bærer:

   * web: cookie `sid` findes, eller
   * native: `Authorization: Session ...` findes
     Hvis ikke -> afvis med **401** og enqueue ikke.
4. Hvis ovenstående passerer -> enqueue task og returnér **202 Accepted** (ingen body).

**Body limits:** `/tasks` afviser requests over en fast max-size (fx 256KB) med **413**.

### Worker feedback loop

Workeren DB-validerer sessionen før task udføres. Herefter rapporterer den tilbage til API-processen:

* `validation_failed(ip)` ved invalid/expired/revoked session
* `validation_ok(ip)` ved valid session (optional, bruges til score decay)

### Blocking policy (entydigt valg)

* Time window: **5 minutter** (fixed window).
* Hard block udløses hvis én af følgende er opfyldt i vinduet:

  * `tasks_failed_validation_in_window >= 20`, eller
  * `tasks_total_in_window >= 10` **og** `failed_ratio >= 0.80`

**Block duration (exponential backoff):**

* 1. gang: 1 minut
* 2. gang: 5 minutter
* 3. gang: 30 minutter
* 4. gang: 2 timer (cap)

**Decay:** ved `validation_ok(ip)` reduceres `tasks_failed_validation_in_window` med 1 (ned til 0).

### Statuskoder

* **401**: mangler session-bærer (ingen enqueue)
* **403**: IP er blocklistet (`blocked_until` aktiv)
* **413**: payload for stor
* **429**: rate limit (for mange tasks i vinduet)
* **202**: accepteret og enqueue

### Operational note

Da blocklisten er in-memory, gælder den pr. API-instans. Dette accepteres i første version.

## Performance: last_seen uden DB-write pr. request

* Undgå at skrive `last_seen_at` på hver request/heartbeat.
* Flush strategi:

  * hold in-memory “dirty” timestamp pr. session
  * opdater DB fx hver 60 sek eller ved state change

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

* `rand` (CSPRNG til session- og device-tokens)
* `hmac`
* `sha2` (HMAC-SHA256)
* `secrecy` (beskyttelse af hemmeligheder i memory)

### Cookies (web sessions)

* `tower-cookies`

### Realtime (SSE/WS)

* `axum` (indbygget SSE og WebSocket support)
* `tokio::sync::broadcast` (session revoke signalering)
* `dashmap` (connection registry)

### Observability

* `tracing`
* `tracing-subscriber`

Der anvendes ikke alternative session-biblioteker eller generiske auth-frameworks. Sessionlogik implementeres eksplicit i applikationen.

## Rust: modulstruktur (anbefalet)

```
src/
  app.rs                 // router + layers
  config.rs              // env/config
  db/mod.rs              // PgPool
  auth/
    session_extractor.rs // cookie/header -> SessionPrincipal
    tokens.rs            // token generation + HMAC
    device.rs            // device key handling + hashing
    policy.rs            // ip/ua/risk checks
  sessions/
    repo.rs              // sqlx queries
    service.rs           // create/revoke/rotate
    gc.rs                // cleanup expired sessions
  devices/
    repo.rs
    service.rs
  stream/
    sse.rs
    ws.rs
    registry.rs          // kill-by-session + active connections
  audit/
    repo.rs
```

## Sikkerhedsnoter (kort)

* Web cookies: `Secure` + `HttpOnly` + `SameSite`.
* State-changing web requests: CSRF-beskyttelse.
* Native tokens: kun opaque + hashed i DB.
* Rate limit på session endpoints.
* Log aldrig tokens/cookies.
