-- Migration 00001: Initial schema setup
-- Creates the root schema and all core tables as defined in spec.

-- Required for gen_random_uuid()
CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- Root schema
CREATE SCHEMA IF NOT EXISTS root;

-- ============================================================
-- root.users
-- ============================================================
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

-- ============================================================
-- root.external_identities
-- ============================================================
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

-- ============================================================
-- root.devices
-- ============================================================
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

-- ============================================================
-- root.sessions
-- ============================================================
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
-- Note: no partial index with now() — queries filter on revoked_utc IS NULL + expires_utc at runtime.
-- The idx_sessions_user_revoked_expires composite index above covers these lookups.

-- ============================================================
-- root.session_connections
-- ============================================================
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

-- ============================================================
-- root.task
-- ============================================================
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

-- ============================================================
-- root.task_type
-- ============================================================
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

-- ============================================================
-- root.service_schema
-- ============================================================
CREATE TABLE IF NOT EXISTS root.service_schema (
  id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  guid        UUID   NOT NULL UNIQUE DEFAULT gen_random_uuid(),

  schema_name TEXT   NOT NULL UNIQUE,

  title       TEXT NULL,
  description TEXT NULL,

  created_utc  TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_utc  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ============================================================
-- root.service_table
-- ============================================================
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

-- ============================================================
-- root.service_datatype
-- ============================================================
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

-- ============================================================
-- root.service_column
-- ============================================================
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

-- ============================================================
-- root.service_function
-- ============================================================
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

-- ============================================================
-- Migration tracking
-- ============================================================
CREATE TABLE IF NOT EXISTS root._migrations (
  id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
  filename    TEXT NOT NULL UNIQUE,
  applied_utc TIMESTAMPTZ NOT NULL DEFAULT now()
);
