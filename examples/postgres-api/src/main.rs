//! `example-postgres-api` serves the API; `example-postgres-api migrate`
//! applies migrations and exits. Otherwise migrations run only when
//! `database.migrate_on_startup` is set, and the PostgreSQL readiness check
//! is registered unless `database.readiness_check` is `false`.

use ferrum_alloy::{AlloyApp, postgres};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = AlloyApp::new("orders-api")
        .version(env!("CARGO_PKG_VERSION"))
        .config_file(concat!(env!("CARGO_MANIFEST_DIR"), "/alloy.toml"));
    let database = app.prepare()?.database.clone();
    let pool = postgres::connect(&database, "orders-api")?;

    if std::env::args().nth(1).as_deref() == Some("migrate") {
        postgres::migrate(&pool, &example_postgres_api::MIGRATOR).await?;
        return Ok(());
    }

    let (router, document) = example_postgres_api::api(pool.clone());
    example_postgres_api::apply_database_settings(app, &pool, &database)
        .await?
        .router(router)
        .openapi(&document)
        .run()
        .await?;
    Ok(())
}
