# Abuse Protection -- lægmandsforklaring

## Hvad er problemet?

Når et API er tilgængeligt på internettet, kan nogen forsøge at oversvømme det med forespørgsler -- enten for at lægge det ned (DoS) eller for at prøve mange ugyldige sessions/tokens (brute force). Vi skal beskytte API'et uden at gøre det langsomt for rigtige brugere.

## Grundprincippet: ingen database-opslag ved indgangen

Hele pointen er at abuse-beskyttelsen kører **100% i hukommelsen** (RAM). Når en request kommer ind, spørger vi aldrig databasen "er denne IP okay?" -- det ville være for langsomt og ville selv kunne bruges til at overbelaste databasen.

I stedet holder vi en simpel "scoretavle" i RAM for hver IP-adresse der sender requests.

## Hvordan det virker -- trin for trin

### 1. Request kommer ind til POST /api/sse

Når en bruger (eller en angriber) sender en POST request, sker følgende i rækkefølge:

```
Request ind  →  For stor?  →  Blokeret IP?  →  Har session?  →  OK, enqueue
                 (413)         (403/429)         (401)            (202)
```

- **Er payload for stor?** Maks 256 KB. Hvis større: 413 Payload Too Large. Slut.
- **Er IP'en blokeret?** Vi slår op i vores in-memory scoretavle. Hvis blokeret: 403 Forbidden. Slut.
- **Er IP'en rate-limited?** Har denne IP sendt for mange requests i de sidste 5 minutter? Hvis ja: 429 Too Many Requests. Slut.
- **Har requesten en session?** Cookie `sid` eller `Authorization: Session ...` header. Hvis nej: 401 Unauthorized. Slut.
- **Alt OK** → Opgaven oprettes og sendes videre til baggrunds-workeren. Svaret er 202 Accepted.

### 2. Baggrunds-workeren giver feedback

Workeren (der kører i baggrunden) tjekker om sessionen faktisk er gyldig i databasen. Den melder tilbage til scoretavlen:

- **Session ugyldig** → `report_validation_failed(ip)` -- tæller fejl op
- **Session gyldig** → `report_validation_ok(ip)` -- tæller fejl ned (decay)

### 3. Scoretavlen per IP

For hver IP holder vi styr på:

| Felt | Hvad det er |
|------|-------------|
| `window_start` | Hvornår det aktuelle 5-minutters vindue startede |
| `tasks_total` | Antal requests i dette vindue |
| `tasks_failed` | Antal mislykkede session-valideringer |
| `blocked_until` | Tidspunkt hvor blokering udløber (hvis blokeret) |
| `block_count` | Hvor mange gange denne IP er blevet blokeret (for eskalering) |
| `last_seen` | Sidst vi så denne IP (for oprydning) |

### 4. Hvornår bliver en IP blokeret?

En IP blokeres hvis en af disse er sand inden for 5-minutters vinduet:

1. **Hård grænse**: 20 eller flere mislykkede valideringer
2. **Ratio-baseret**: Mindst 10 requests OG 80% eller flere fejlede

### 5. Hvor længe varer en blokering?

Blokeringerne eskalerer (backoff):

| Gang | Varighed |
|------|----------|
| 1. blokering | 1 minut |
| 2. blokering | 5 minutter |
| 3. blokering | 30 minutter |
| 4+ blokering | 2 timer (maks) |

En angriber der bliver ved får altså længere og længere blokeringer.

### 6. Rate limiting (før blokering)

Selv uden fejl er der en grænse: maks 100 requests per 5-minutters vindue per IP. Overstiges den, får man 429 (Too Many Requests) uden at blive blokeret.

### 7. Oprydning

Hvert 10. minut kigger systemet igennem alle IP-poster og fjerner dem der ikke har været aktive i 6 timer. Det sikrer at hukommelsesforbruget ikke vokser ubegrænset.

## Statuskoder

| Kode | Betydning | Årsag |
|------|-----------|-------|
| 202 | Accepted | Alt OK, opgave enqueued |
| 401 | Unauthorized | Ingen session cookie/header |
| 403 | Forbidden | IP er blokeret pga. abuse |
| 413 | Payload Too Large | Body over 256 KB |
| 429 | Too Many Requests | Rate limit overskredet |

## Flowdiagram

```
                    ┌─────────────┐
                    │  Request    │
                    │  POST /sse  │
                    └──────┬──────┘
                           │
                    ┌──────▼──────┐
                    │ Body > 256KB?│──── Ja ───→ 413
                    └──────┬──────┘
                           │ Nej
                    ┌──────▼──────┐
                    │ IP blokeret? │──── Ja ───→ 403
                    └──────┬──────┘
                           │ Nej
                    ┌──────▼──────┐
                    │ Rate limited?│──── Ja ───→ 429
                    └──────┬──────┘
                           │ Nej
                    ┌──────▼──────┐
                    │ Har session? │──── Nej ──→ 401
                    └──────┬──────┘
                           │ Ja
                    ┌──────▼──────┐
                    │ Opret task  │
                    │ Enqueue     │
                    │ Return 202  │
                    └──────┬──────┘
                           │
              ┌────────────▼────────────┐
              │    Baggrunds-worker     │
              │  Validerer session i DB │
              └────────────┬────────────┘
                     ┌─────┴─────┐
                     │           │
                  Gyldig      Ugyldig
                     │           │
              decay fejl    tæl fejl op
              (-1 per ok)   (kan trigger blok)
```

## Implementeringsfiler

- [ip_reputation.rs](../src/abuse/ip_reputation.rs) -- Selve scoretavlen (DashMap, tæller, blokering)
- [session_extractor.rs](../src/auth/session_extractor.rs) -- Parser cookie/header fra request
- [sse.rs](../src/stream/sse.rs) -- POST /api/sse handler med alle tjek
- [main.rs](../src/main.rs) -- Starter oprydnings-task hvert 10. minut

## Hvad dette IKKE beskytter mod

- DDoS fra tusindvis af forskellige IP'er (kræver ekstern firewall/CDN)
- Application-level angreb efter session er valideret (det er workerens ansvar)
- Angreb mod andre endpoints end POST /api/sse (de får egen beskyttelse senere)

Systemet er designet til at stoppe de mest almindelige angreb: brute force sessions, flooding fra enkelt-IP'er, og oversized payloads -- alt sammen uden at røre databasen.
