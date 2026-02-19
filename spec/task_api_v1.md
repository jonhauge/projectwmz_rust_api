# Task API v1 — POST /task + GET /sse (global stream)

Dette dokument indeholder:

* JSON Schema'er (Draft 2020-12) til **POST /task** og **GET /sse** events
* anbefalet wire-format for SSE
* forklaring af felter og hvordan de egner sig til **code generation** (Rust/TS/Go osv.)

> Bemærk: `/sse` er en **global** stream (ingen `{id}` i path). Filtrering sker via query params.

---

## 1) Endpoint kontrakter (overblik)

### POST /task

* Opretter en async task (fire-and-forget)
* **Destination for en task er altid en handler/service** (resolveres server-side via `task_type` → handler/service routing)
* Returnerer hurtigt: `202 Accepted` med `task_guid` (og echo af `client_task_guid`)

### GET /sse

* Server-Sent Events stream for **alle tasks**
* Klienten filtrerer via query params (f.eks. `client_task_guid`, `task_guid`, `group_id`, `task_type_prefix`)
* SSE understøtter `Last-Event-ID` for resume

---

## 2) POST /task — JSON Schema

**Schema ID**

* `https://schemas.jonhauge.com/tasks/v1/task-create-request.json`

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://schemas.jonhauge.com/tasks/v1/task-create-request.json",
  "title": "TaskCreateRequest",
  "type": "object",
  "additionalProperties": false,
  "required": ["task_type", "input", "client_task_guid"],
  "properties": {
    "task_type": {
      "type": "string",
      "minLength": 3,
      "maxLength": 120,
      "pattern": "^[a-z][a-z0-9_-]*(\\.[a-z][a-z0-9_-]*){2,}(@v[0-9]+)?$",
      "description": "Namespaced type: domain.handler.action[@vN], e.g. 'llm.chat.generate@v1'"
    },
    "input": {
      "type": "object",
      "description": "Task-specific input payload (plain JSON)."
    },
    "client_task_guid": {
      "type": "string",
      "format": "uuid",
      "description": "Mandatory client-side correlation ID. Echoed on all SSE events."
    },
    "ttl_seconds": {
      "type": "integer",
      "minimum": 1,
      "maximum": 2592000,
      "description": "Optional TTL in seconds for task retention/results (max 30 days)."
    },
    "priority": {
      "type": "integer",
      "minimum": 0,
      "maximum": 10,
      "default": 5
    },
    "idempotency_key": {
      "type": "string",
      "minLength": 1,
      "maxLength": 200,
      "description": "Optional idempotency key to prevent duplicate task creation."
    },
    "metadata": {
      "type": "object",
      "additionalProperties": true,
      "description": "Optional caller-defined metadata (trace_id, tenant_id, etc.)."
    }
  }
}
```

### POST /task — response

* Status: `202 Accepted`
* Body:

```json
{
  "task_guid": "f3e43f0d-2a7a-4b9a-a8b1-62e1f7e6d6fe",
  "client_task_guid": "e0d1c17b-5d7d-4c4e-9f5a-4b3fa08f2a6a",
  "status": "queued",
  "created_utc": "2026-02-17T12:00:00Z"
}
```

---

## 3) GET /sse — query params (filtrering)

Alle optional:

* `task_guid` (uuid) — kun events for én task
* `client_task_guid` (uuid) — korrelér events for én create-flow
* `task_type_prefix` (string) — fx `llm.chat.` for prefix-filter

Resume:

* HTTP header: `Last-Event-ID: <event_id>`

---

## 4) SSE event wire-format

```
id: 018fa2f2b6c1
event: task.progress
data: {"event_id":"018fa2f2b6c1","event_type":"task.progress",...}
```

---

## 5) GET /sse — TaskEvent JSON Schema

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://schemas.jonhauge.com/tasks/v1/task-event.json",
  "title": "TaskEvent",
  "type": "object",
  "additionalProperties": false,
  "required": ["event_id", "event_type", "task_guid", "timestamp", "client_task_guid"],
  "properties": {
    "event_id": {
      "type": "string",
      "minLength": 8,
      "maxLength": 128
    },
    "event_type": {
      "type": "string",
      "enum": [
        "task.created",
        "task.queued",
        "task.started",
        "task.progress",
        "task.delta",
        "task.succeeded",
        "task.failed",
        "task.cancelled",
        "task.timed_out"
      ]
    },
    "task_guid": { "type": "string", "format": "uuid" },
    "task_type": { "type": "string" },
    "client_task_guid": { "type": "string", "format": "uuid" },
    "timestamp": { "type": "string", "format": "date-time" },
    "data": { "type": "object" }
  }
}
```

### data payloads pr event_type

* `task.progress`: `{ "progress": 0.42 }`
* `task.delta`: `{ "delta": "partial chunk" }`
* `task.succeeded`: `{ "result": { "output": {...}, "artifacts": [] } }`
* `task.failed`: `{ "error": { "code": "MODEL_TIMEOUT", "message": "...", "retryable": true } }`
