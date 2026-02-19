# Beslutninger og spec-tilføjelser

Dokumenterer beslutninger der afviger fra eller tilføjer til den originale spec.

---

## 1. Endpoint prefix: `/api/`

Alle endpoints placeres under `/api/` for sikkerhed og separation of concerns.

| Original spec | Ny endpoint |
|---------------|-------------|
| `GET /auth/login` | `GET /api/auth/login` |
| `GET /auth/callback` | `GET /api/auth/callback` |
| `POST /auth/native/session` | `POST /api/auth/native/session` |
| `POST /auth/logout` | `POST /api/auth/logout` |
| `GET /auth/me` | `GET /api/auth/me` |
| `POST /sse` | `POST /api/task` (ny kontrakt, se task_api_v1.md) |
| `GET /sse` | `GET /api/sse` (global stream med query param filtering) |
| `GET /ws` | `GET /api/ws` |

**Konsekvens:** FoxIDs redirect URL skal opdateres til `http://localhost:8080/api/auth/callback`.

---

## 2. Cookie: SameSite=Strict

Spec sagde `SameSite=Lax`. Overridden til `SameSite=Strict` for maksimal sikkerhed.

Cookie policy:
- `Set-Cookie: sid=<session_id>; Secure; HttpOnly; SameSite=Strict; Path=/api`

`Path=/api` sikrer at cookie kun sendes til API routes.

---

## 3. Debug error dump system

Tilføjelse: `./debug/` mappe hvor runtime errors dumpes som JSON filer.

- Filnavn: `YYYY-MM-DD_HH-MM-SS_<error_id>.error.json`
- Indhold: timestamp, error_id, error_type, message, backtrace, context
- Panic hook installeres ved startup
- 500-level errors dumpes automatisk
- Worker task errors dumpes

---

## 4. DB credentials

Localhost default: `postgres` / `postgres` (ikke `admin` / `admin` som nævnt i spec.md).

---

## 5. Test-infrastruktur

Tre test-niveauer:
1. **Unit tests** - inline `#[cfg(test)]`, ingen DB/netværk
2. **Integration tests** - dedikeret `wmz_test` database
3. **API tests** - fuld stack med mocked FoxIDs (wiremock)

---

## 6. GET /api/auth/me - undtagelse

`GET /api/auth/me` er en undtagelse fra "no DB on ingress" reglen.
Endpointet læser direkte fra DB (read-only, lav risiko) for at returnere brugerinfo.

---

## 7. Task API v1: POST /task erstatter POST /sse

Task-oprettelse er flyttet fra `POST /sse` til `POST /api/task` med struktureret JSON Schema.

Nøgleændringer:
- **task_type**: Namespaced format `domain.handler.action[@vN]` (fx `llm.chat.generate@v1`)
- **client_task_guid**: Obligatorisk client-side korrelations-ID (echoes på alle SSE events)
- **input**: Struktureret input payload (erstatter fri `payload`)
- **Nye felter**: `ttl_seconds`, `priority`, `idempotency_key`, `metadata`
- **SSE er global**: `GET /api/sse` er én stream, filtreret via query params
- **SSE events**: Strukturerede `TaskEvent` med 9 event types

Se [task_api_v1.md](task_api_v1.md) for komplet spec.

---

## 8. Cookie-håndtering: manual Set-Cookie headers

`tower-cookies` 0.10 er inkompatibel med `axum` 0.8 (bruger `axum-core` 0.4 vs 0.5).
Cookies håndteres derfor via manuelle `Set-Cookie` response headers.

- `CookieManagerLayer` er fjernet fra middleware stack
- `tower-cookies` er fjernet fra Cargo.toml
- Callback sætter cookie via `Set-Cookie` header på redirect response
- Logout rydder cookie via `Max-Age=0`

---

## 9. Native session token format

Native session tokens har formatet `{session_guid}.{secret}`:

- **GUID-delen** muliggør O(1) session lookup (UNIQUE index på `sessions.guid`)
- **Secret-delen** HMAC-hashes med `SESSION_PEPPER` og sammenlignes med `session_secret_hash` i DB
- Klienten sender: `Authorization: Session {guid}.{secret}`
- Web cookies indeholder kun session GUID (sikkerhed via HttpOnly/Secure/SameSite=Strict)

---

## 10. OIDC discovery ved startup

OidcClient oprettes ved startup via `.well-known/openid-configuration`.
Hvis FoxIDs er utilgængelig ved startup, kører API'et stadig — auth endpoints returnerer 500.
Pending OIDC states (state → code_verifier) ryddes automatisk efter 10 minutter.

---

## 11. Auto-opret database ved startup

Spec'en beskriver at API'et skal oprette **schema og tabeller** via migrationer, men nævner ikke selve databasen.

Tilføjelse: Hvis API'et kan forbinde til Postgres-serveren men den konfigurerede database (`DB_LOCAL_DATABASE`) ikke findes, skal API'et automatisk oprette den, inden migrationer køres. Dette forenkler first-time setup.
