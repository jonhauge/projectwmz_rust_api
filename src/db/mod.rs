use sqlx::{Executor, PgPool, Row};
use std::time::Duration;
use tracing::{info, warn};

use crate::config::AppConfig;

/// Migration files embedded at compile time.
const MIGRATIONS: &[(&str, &str)] = &[
    ("00001_init.sql", include_str!("../../migrations/00001_init.sql")),
];

/// Attempt to connect to Postgres. Tries localhost first, then WmzDbConnectionString env var.
/// Returns None if no database is available (API continues without DB).
pub async fn connect_db(config: &AppConfig) -> Option<PgPool> {
    // 1. Try localhost with configured credentials
    let local_url = config.local_db_url();
    info!(url = %local_url, "attempting local database connection");

    match try_connect(&local_url).await {
        Ok(pool) => {
            info!("connected to local database");
            if let Err(e) = run_migrations(&pool).await {
                warn!(error = %e, "migration failed");
            }
            return Some(pool);
        }
        Err(_) => {
            // Database might not exist yet — try creating it
            info!(db = %config.db_local_database, "database not available, attempting to create it");
            if let Some(pool) = try_create_and_connect(config).await {
                return Some(pool);
            }
            info!("local database not available, trying WmzDbConnectionString");
        }
    }

    // 2. Try WmzDbConnectionString env var
    if let Ok(conn_str) = std::env::var("WmzDbConnectionString") {
        match try_connect(&conn_str).await {
            Ok(pool) => {
                info!("connected to database via WmzDbConnectionString");
                if let Err(e) = run_migrations(&pool).await {
                    warn!(error = %e, "migration failed");
                }
                return Some(pool);
            }
            Err(e) => {
                warn!(error = %e, "WmzDbConnectionString connection failed");
            }
        }
    }

    warn!("no database available - running without database");
    None
}

/// Try connecting to the `postgres` maintenance database, create the target database if missing, then connect.
async fn try_create_and_connect(config: &AppConfig) -> Option<PgPool> {
    let maintenance_url = format!(
        "postgres://{}:{}@{}:{}/postgres",
        config.db_local_user,
        config.db_local_password,
        config.db_local_host,
        config.db_local_port,
    );

    let maintenance_pool = match try_connect(&maintenance_url).await {
        Ok(pool) => pool,
        Err(e) => {
            info!(error = %e, "cannot reach Postgres server");
            return None;
        }
    };

    let db_name = &config.db_local_database;
    let escaped = db_name.replace('"', "\"\"");

    ensure_database_exists(&maintenance_pool, db_name, &escaped).await?;
    maintenance_pool.close().await;

    // Connect and run migrations (idempotent — all DDL uses IF NOT EXISTS)
    let target_url = config.local_db_url();
    let pool = try_connect(&target_url).await.ok()?;

    if let Err(e) = run_migrations(&pool).await {
        warn!(error = %e, "migration failed");
    }

    info!("database ready");
    Some(pool)
}

/// Create the database if it does not exist.
async fn ensure_database_exists(
    maintenance_pool: &PgPool,
    db_name: &str,
    escaped: &str,
) -> Option<()> {
    let exists: bool = sqlx::query("SELECT EXISTS(SELECT 1 FROM pg_database WHERE datname = $1)")
        .bind(db_name)
        .fetch_one(maintenance_pool)
        .await
        .ok()?
        .get(0);

    if !exists {
        let create_sql = format!("CREATE DATABASE \"{}\"", escaped);
        info!(db = %db_name, "creating database");
        if let Err(e) = maintenance_pool.execute(create_sql.as_str()).await {
            warn!(error = %e, "failed to create database");
            return None;
        }
        info!(db = %db_name, "database created successfully");
    }
    Some(())
}

/// Try to connect with a short timeout so we don't hang if DB is unreachable.
async fn try_connect(url: &str) -> Result<PgPool, sqlx::Error> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await?;

    // Verify the connection actually works
    sqlx::query("SELECT 1").execute(&pool).await?;
    Ok(pool)
}

/// Run database migrations. Tracks applied migrations in root._migrations.
async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::Error> {
    // First, ensure the root schema and migrations table exist (bootstrap).
    // We run the pgcrypto + schema + migrations table creation directly,
    // since the migration file itself needs the schema to exist for tracking.
    pool.execute(
        r#"
        CREATE EXTENSION IF NOT EXISTS pgcrypto;
        CREATE SCHEMA IF NOT EXISTS root;
        CREATE TABLE IF NOT EXISTS root._migrations (
            id          BIGINT PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
            filename    TEXT NOT NULL UNIQUE,
            applied_utc TIMESTAMPTZ NOT NULL DEFAULT now()
        );
        "#,
    )
    .await?;

    for (filename, sql) in MIGRATIONS {
        // Check if already applied
        let already_applied: bool = sqlx::query(
            "SELECT EXISTS(SELECT 1 FROM root._migrations WHERE filename = $1)",
        )
        .bind(filename)
        .fetch_one(pool)
        .await?
        .get(0);

        if already_applied {
            info!(migration = filename, "already applied, skipping");
            continue;
        }

        info!(migration = filename, "applying migration");
        pool.execute(*sql).await?;

        // Record that this migration has been applied
        sqlx::query("INSERT INTO root._migrations (filename) VALUES ($1)")
            .bind(filename)
            .execute(pool)
            .await?;

        info!(migration = filename, "migration applied successfully");
    }

    info!("all migrations complete");
    Ok(())
}
