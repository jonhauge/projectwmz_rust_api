# Project WMZ Rust API
Dette projekt er rent API som skrives i Rust. APIet skal være 100% async så der skal være et minimum af REST og gl.dags CRUD operationer. 

## Project Structure
Der skal være git i denne mappe.
Der skal oprettes et rust project ved navn "projectwmz_rust_api" i roden ad denne mappe.
Der skal oprettes en src mappe i roden af denne mappen.


## Authentication
APIet skal integrere med IODC som beskrevet i filen foxids.md for at sikre at kun autoriserede brugere kan få adgang til det. Dette kan gøres ved hjælp af en ekstern OAuth2 udbyder eller ved at implementere en simpel token-baseret autentificering.

## Database
APIet skal kunne håndtere Postgres.

### Localhost Database Check
Når rust APIet starter op skal det tjekke localhost på standard port for at se om der er en postgres database tilgængelig (brugernavn:admin pw:admin). Hvis der er det, skal APIet oprette forbindelse til databasen og være klar til at håndtere forespørgsler, der involverer databaseoperationer. Hvis der ikke er en database tilgængelig, skal APIet logge en advarsel og fortsætte med at køre uden databaseforbindelse. APIet skal kunne håndtere forespørgsler, der involverer databaseoperationer, hvis en database er tilgængelig. Hvis der ikke er en database tilgængelig, skal APIet logge en advarsel og fortsætte med at køre uden databaseforbindelse. Dette sikrer, at APIet stadig kan fungere og håndtere andre typer forespørgsler, selvom databaseforbindelsen ikke er tilgængelig.

Når APIet starter op, skal det først tjekke for en lokal Postgres database på standard port med brugernavn "admin" og password "admin". Hvis denne postgres server er tilgængelig, skal APIet oprette forbindelse til den og være klar til at håndtere databaseoperationer. Hvis den lokale database ikke er tilgængelig, skal APIet tjekke for en miljøvariabel ved navn WmzDbConnectionString. Hvis denne variabel er sat, skal APIet forsøge at oprette forbindelse til den database, der er angivet i connection stringen. Hvis forbindelsen lykkes, skal APIet være klar til at håndtere databaseoperationer. Hvis forbindelsen mislykkes, skal APIet logge en advarsel og fortsætte med at køre uden databaseforbindelse. Dette sikrer, at APIet kan fungere både med en lokal database og med en ekstern database, afhængigt af hvad der er tilgængeligt.

### WmzDbConnectionString
hvis der ikke er en lokal database tilgængelig, skal APIet tjekke for en miljøvariabel ved navn WmzDbConnectionString. Hvis denne variabel er sat, skal APIet forsøge at oprette forbindelse til den database, der er angivet i connection stringen. Hvis forbindelsen lykkes, skal APIet være klar til at håndtere forespørgsler, der involverer databaseoperationer. Hvis forbindelsen mislykkes, skal APIet logge en advarsel og fortsætte med at køre uden databaseforbindelse. Dette giver fleksibilitet til at bruge en ekstern database, hvis en lokal database ikke er tilgængelig.

### Database schema
Der skal oprettes et database schema, der indeholder de nødvendige tabeller og relationer for at understøtte APIets funktionalitet. Dette kan inkludere tabeller for brugere, opgaver, resultater og andre relevante entiteter. Schemaet skal designes med tanke på ydeevne og skalerbarhed, og det skal være i stand til at håndtere de forventede datamængder og forespørgsler effektivt.

Rust APIet skal selv oprette det nødvendige database schema, hvis det ikke allerede findes, når det starter op og opretter forbindelse til databasen. Dette kan gøres ved hjælp af en migrationsløsning som `diesel` eller `sqlx`, som kan håndtere oprettelsen og opdateringen af database schemaet baseret på definerede migrationer. Når APIet starter op og opretter forbindelse til databasen, skal det tjekke for eksistensen af de nødvendige tabeller og relationer. Hvis de ikke findes, skal APIet køre de nødvendige migrationer for at oprette schemaet, så det er klar til at håndtere forespørgsler, der involverer databaseoperationer. Dette sikrer, at APIet kan fungere korrekt, selv hvis det starter op med en tom database, og det forenkler deployment-processen ved at automatisere oprettelsen af database schemaet.

#### Root Schema
Rust skal oprette et skema ved navn `root` i databasen, hvis det ikke allerede findes. Dette skema vil indeholde alle de nødvendige tabeller og relationer for at understøtte APIets funktionalitet. Ved at oprette et dedikeret skema kan APIet organisere sine data bedre og undgå konflikter med andre applikationer, der måtte bruge samme database. Når APIet starter op og opretter forbindelse til databasen, skal det tjekke for eksistensen af root skemaet. Hvis det ikke findes, skal APIet oprette det og derefter køre de nødvendige migrationer for at oprette de nødvendige tabeller og relationer inden for dette skema. Dette sikrer, at APIet har en velstruktureret database at arbejde med, og det forenkler vedligeholdelsen og administrationen af databasen på lang sigt.

##### Task (`task`) Table
Inden for root skemaet skal der oprettes en tabel ved navn `task`, som vil indeholde oplysninger om de opgaver, der oprettes og behandles af APIet. Denne tabel kan have kolonner som `id` (unik identifier), `guid` (unik random guid), `payload` (JSON payload), `payload_type` (type af payload), `request_details` (JSON med detaljer om requesten, såsom headers og query params), `status` (status for opgaven, f.eks. "pending", "in_progress", "completed", "failed"), `result` (JSON med resultatet af opgaven, hvis den er færdigbehandlet) og `created_at` (timestamp for hvornår opgaven blev oprettet). Ved at have en dedikeret tasks tabel kan APIet effektivt gemme og hente oplysninger om opgaverne, hvilket er afgørende for at kunne håndtere forespørgsler og give opdateringer til klienterne om status for deres opgaver.

id BIGINT PRIMARY KEY auto increment,
guid UUID NOT NULL UNIQUE default gen_random_uuid(),
payload JSONB NOT NULL,
payload_type VARCHAR(255) NOT NULL,
request_details JSONB NOT NULL,
status VARCHAR(50) NOT NULL,    

##### User (`user`) Table
Inden for root skemaet skal der også oprettes en tabel ved navn `user`, som vil indeholde oplysninger om de brugere, der har adgang til APIet. Denne tabel kan have kolonner som `id` (unik identifier), `username` (brugernavn), `password_hash` (hash af brugerens password), `email` (e-mailadresse) og `created_at` (timestamp for hvornår brugeren blev oprettet). Ved at have en dedikeret users tabel kan APIet effektivt håndtere autentificering og autorisation af brugere, hvilket er afgørende for at sikre, at kun autoriserede brugere kan få adgang til APIets funktionalitet.



### Database Connection Pool
For at håndtere databaseforbindelser effektivt, skal APIet implementere en database connection pool. Dette kan gøres ved hjælp af en Rust crate som `r2d2` eller `deadpool`. Connection poolen vil hjælpe med at genbruge databaseforbindelser og forbedre ydeevnen ved at undgå overheadet ved at oprette og lukke forbindelser for hver forespørgsel.

## Rust klasser og strukturer
Der skal oprettes relevante Rust klasser og strukturer for at repræsentere data og forretningslogik i APIet. Dette kan inkludere modeller for brugere, opgaver, resultater og andre relevante entiteter.

### WmzTask
En Rust struktur der minder om en Task i C#, der repræsenterer en opgave i systemet. Denne struktur kan indeholde felter som guid, payload, payload type, request detaljer (headers, query params, etc) og andre relevante oplysninger om opgaven. en WmzTask skal også kunne rumme et resultat, som kan være en JSON payload eller en fejlmeddelelse, afhængigt af udfaldet af opgaven.


## Background Worker
Der skal implementeres en baggrundsarbejder, som kan håndtere asynkrone opgaver, såsom at behandle data, sende e-mails eller udføre andre tidskrævende operationer. Dette kan gøres ved hjælp af Rust's async funktioner og en task queue, såsom `tokio::sync::mpsc` eller `async_channel`.


## API Endpoints
APIet skal have følgende endpoints:
Endpoints som tilgås udefra har aldrig direkte forbindelse til databse eller andre services. 


### Authentication Endpoints
APIet skal bruge FoxIDS eller en anden OAuth2 udbyder til autentificering. Der skal implementeres endpoints for login, token refresh og eventuelt user registration, afhængigt af kravene til systemet. Disse endpoints vil håndtere autentificering og token management for brugerne, så de kan få adgang til de beskyttede endpoints i APIet.

Der etableres et endpoint som skal sende brugeren til FoxIDS login siden for at logge ind. Når brugeren har logget ind, vil de blive omdirigeret tilbage til APIet med en authorization code, som APIet kan bruge til at få et access token fra FoxIDS. Dette access token kan derefter bruges til at autentificere efterfølgende requests til APIet. Der skal også implementeres et endpoint for token refresh, som brugerne kan bruge til at få et nyt access token, når det nuværende token er ved at udløbe. Dette sikrer, at brugerne kan opretholde en aktiv session uden at skulle logge ind igen, og det forbedrer brugeroplevelsen ved at gøre autentificering mere sømløs. Der kan også implementeres et endpoint for user registration, hvis det er nødvendigt for systemet. Dette endpoint vil tillade nye brugere at oprette en konto ved at sende deres oplysninger (f.eks. brugernavn, e-mail og password) til APIet. APIet kan derefter oprette en ny bruger i databasen og eventuelt sende en bekræftelses-e-mail til den nye bruger for at aktivere deres konto. Dette giver mulighed for at udvide systemet til at håndtere flere brugere og forbedrer tilgængeligheden af APIet.


### Server Side Events (SSE)

#### POST /sse
Dette endpoint bruges til at oprette en ny opgave i systemet. Når en klient sender. en POST-anmodning til dette endpoint med en JSON-payload, oprettes der et nyt WmzTask-objekt i Rust. Dette objekt indeholder alle relevante oplysninger om opgaven, herunder et unikt random guid, request payload, payload type og alle detaljer om requesten (headers, query params, etc).
Der etableres et POST endpoint på "/sse". Endpointet opretter et rust object kaldet WmzTask og tilføjer følgende til objectet:
- et unikt random guid
- request payload
- payload type mv.
- alle detaljer om requesten (headers, query params, etc) 

Responsen fra dette endpoint kan indeholde det unikke WmzTask guid og en besked om, at opgaven er oprettet og vil blive behandlet. Klienten kan derefter bruge dette guid til at lytte på opdateringer om opgavens status via GET /sse endpointet.

Hvis endpointet ikke allerede har sat en sikker ssl server side cookie, skal det gøre det ved første POST request. Dette sikrer, at klienten har en sikker cookie, som kan bruges til autentificering og session management i efterfølgende requests.

#### GET /sse


Klienten (browser eller anden API consumer) kan derefter lytte på dette endpoint via GET for at modtage opdateringer i realtid om status for deres opgaver. Når en opgave er oprettet, kan klienten modtage en besked med det unikke guid og andre relevante oplysninger.

Task objectet sendes derefter til en Channel(C#)-lignende struktur (WmzTaskChannel) i Rust, hvor det kan behandles asynkront af en worker eller en anden del af systemet.

Når der postes JSON til dette endpoint oprettes der et task object i rust. Objectet tildeles et unik random guid og 

## WebSocket
WebSocket kan også bruges som et alternativ til Server Side Events (SSE) for at give en mere interaktiv oplevelse for klienten. Klienten kan oprette forbindelse til et WebSocket endpoint og sende en besked med det unikke guid for deres opgave. Serveren kan derefter sende opdateringer om opgavens status tilbage til klienten via WebSocket-forbindelsen i realtid. Dette kan være nyttigt, hvis klienten ønsker at modtage mere detaljerede opdateringer eller ønsker at interagere med serveren på en mere dynamisk måde.
Der kan også implementeres et WebSocket endpoint, som klienter kan oprette forbindelse til for at modtage opdateringer i realtid om status for deres opgaver. Dette kan være et alternativ til Server Side Events (SSE) og kan give en mere interaktiv oplevelse for klienten. Klienten kan sende en besked til WebSocket endpointet med det unikke guid for deres opgave, og serveren kan derefter sende opdateringer om opgavens status tilbage til klienten via WebSocket-forbindelsen.


## Asynchronous Task Processing    
Når en WmzTask oprettes, sendes den til WmzTaskChannel for asynkron behandling. En baggrundsarbejder lytter på denne kanal og behandler opgaverne, når de modtages. Arbejderen kan udføre forskellige operationer baseret på opgavens payload og type, såsom at behandle data, sende e-mails eller udføre andre tidskrævende opgaver. Resultaterne af behandlingen kan gemmes i databasen eller sendes tilbage til klienten via en callback URL, WebSocket eller SSE, afhængigt af hvordan klienten ønsker at modtage opdateringer om opgavens status.

### WmzTaskChannel
Channel-lignende struktur i Rust, hvor WmzTask objekter kan sendes til for asynkron behandling. Dette kan implementeres ved hjælp af Rust's async kanaler, såsom `tokio::sync::mpsc` eller `async_channel`.

Der kører en løbende worker i baggrunden, som lytter på WmzTaskChannel for nye opgaver. Når en opgave modtages, kan den behandles asynkront, og resultaterne kan gemmes i databasen eller sendes tilbage til klienten via en callback URL eller WebSocket eller SSE.