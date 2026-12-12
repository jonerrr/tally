mod catalog;
mod editor_api;
mod images;
mod lineup;
mod server;
mod sources;
mod stream;
#[cfg(test)]
#[path = "tests/http.rs"]
mod tests;
mod tuner_http;

use std::env;
use std::path::PathBuf;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug)]
pub(crate) struct UserError(pub String);

impl std::fmt::Display for UserError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}

impl std::error::Error for UserError {}

#[derive(Debug)]
struct PublishConflict;

impl std::fmt::Display for PublishConflict {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("The draft, published lineup, guide, or catalog changed. Reload the editor and review the changes again.")
    }
}

impl std::error::Error for PublishConflict {}

#[tokio::main]
async fn main() -> Result<()> {
    let data_dir = env::var_os("DATA_DIR").map_or_else(|| PathBuf::from("data"), PathBuf::from);
    server::serve(data_dir).await
}

fn optional_env(key: &'static str) -> Result<Option<String>> {
    match env::var(key) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(_) => Err(format!("{key} must be valid Unicode").into()),
    }
}
