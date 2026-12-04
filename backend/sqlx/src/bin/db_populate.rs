//! Populates the dev database with the canonical fixture: the canonical
//! snapshot (`SNAPSHOT_JSON`) is loaded into the database in one
//! transaction, so the dev user exists with the canonical workshop's data
//! and a resolvable provider and `GET /dev/login` can mint a session.
//!
//! It loads the fixture into an empty (reset) database — the dev workflow
//! resets the database before populating — so a re-run over a populated
//! database fails loudly on the duplicate inserts (reset first).
//!
//! Run: `DATABASE_URL=… cargo run -p tb_sqlx --bin db-populate`

use tb_sqlx::{DbPool, populate};

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let url = std::env::var("DATABASE_URL").expect(
        "DATABASE_URL is not set — the dev database to populate is named by \
         DATABASE_URL (a .env in the working directory is read first)",
    );

    let pg_pool = sqlx::PgPool::connect(&url).await?;
    let pool = DbPool::new(pg_pool).await?;

    populate(&pool).await?;
    println!(
        "Populated the dev database: loaded the canonical fixture (the dev \
         user now exists with the workshop's data and a resolvable provider)."
    );
    Ok(())
}
