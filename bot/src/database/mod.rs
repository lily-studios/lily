//! Typed MongoDB persistence layer.

pub mod models;

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use dashmap::DashSet;
use futures::TryStreamExt;
use mongodb::{
    Client, Collection, Database as MongoDatabase, IndexModel,
    bson::{Document, doc},
    options::{ClientOptions, IndexOptions},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::utils::now_ms;
use models::MongoModel;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseStatus {
    pub connected: bool,
    pub db_name: String,
    pub ping: Option<f64>,
    pub collections: Vec<String>,
    pub cached_collections: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<std::collections::BTreeMap<String, u64>>,
}

pub struct Database {
    client: Client,
    db: MongoDatabase,
    db_name: String,
    connected: AtomicBool,
    touched_collections: DashSet<String>,
}

impl Database {
    pub async fn new(uri: &str, db_name: impl Into<String>) -> mongodb::error::Result<Self> {
        let db_name = db_name.into();
        if db_name.is_empty()
            || db_name.len() > 63
            || db_name.chars().any(|c| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '/' | '\\' | '.' | '"' | '$' | '*' | '<' | '>' | ':' | '|' | '?' | '\0'
                    )
            })
        {
            return Err(mongodb::error::Error::custom("Invalid database name."));
        }
        let mut options = ClientOptions::parse(uri).await?;
        options.server_selection_timeout = Some(Duration::from_secs(10));
        options.connect_timeout = Some(Duration::from_secs(10));
        let client = Client::with_options(options)?;
        let db = client.database(&db_name);

        Ok(Self {
            client,
            db,
            db_name,
            connected: AtomicBool::new(false),
            touched_collections: DashSet::new(),
        })
    }

    pub async fn connect(&self) -> mongodb::error::Result<()> {
        if self.connected.load(Ordering::Acquire) {
            return Ok(());
        }

        self.db.run_command(doc! { "ping": 1 }).await?;
        self.ensure_indexes().await?;
        self.connected.store(true, Ordering::Release);
        tracing::info!(database = %self.db_name, "Connected to database");
        Ok(())
    }

    async fn ensure_indexes(&self) -> mongodb::error::Result<()> {
        let cases = self.db.collection::<Document>("cases");
        cases
            .create_index(
                IndexModel::builder()
                    .keys(doc! { "metadata.caseId": 1 })
                    .options(
                        IndexOptions::builder()
                            .unique(true)
                            .sparse(true)
                            .name("case_id_unique".to_owned())
                            .build(),
                    )
                    .build(),
            )
            .await?;
        cases
            .create_index(
                IndexModel::builder()
                    .keys(doc! {
                        "metadata.guildId": 1, "userId": 1, "type": 1, "createdAt": -1, "_id": -1
                    })
                    .build(),
            )
            .await?;
        Ok(())
    }

    pub async fn disconnect(&self) -> mongodb::error::Result<()> {
        let was_connected = self.connected.swap(false, Ordering::AcqRel);

        // MongoDB's driver tracks background work across Client clones.
        // Drain the shared client even when the initial ping failed, because a
        // topology monitor may already have been started by that attempt.
        self.client.clone().shutdown().await;

        if was_connected {
            tracing::info!(database = %self.db_name, "Disconnected from database");
        }
        Ok(())
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    fn collection<T>(&self) -> Collection<T>
    where
        T: MongoModel,
    {
        self.touched_collections.insert(T::COLLECTION.to_owned());
        self.db.collection::<T>(T::COLLECTION)
    }

    pub async fn add<T>(&self, mut record: T) -> mongodb::error::Result<T>
    where
        T: MongoModel,
    {
        let now = now_ms();
        record.set_created_at(now);
        record.set_updated_at(now);

        self.collection::<T>().insert_one(&record).await?;
        Ok(record)
    }

    pub async fn get<T>(&self, filter: Document) -> mongodb::error::Result<Vec<T>>
    where
        T: MongoModel,
    {
        self.collection::<T>()
            .find(filter)
            .await?
            .try_collect()
            .await
    }

    pub async fn find_one<T>(&self, filter: Document) -> mongodb::error::Result<Option<T>>
    where
        T: MongoModel,
    {
        self.collection::<T>().find_one(filter).await
    }

    pub async fn update<T>(
        &self,
        filter: Document,
        mut update: Document,
    ) -> mongodb::error::Result<bool>
    where
        T: MongoModel,
    {
        update.insert("updatedAt", now_ms());
        let result = self
            .collection::<T>()
            .update_one(filter, doc! { "$set": update })
            .await?;
        Ok(result.matched_count > 0)
    }

    pub async fn upsert<T>(
        &self,
        filter: Document,
        mut update: Document,
    ) -> mongodb::error::Result<bool>
    where
        T: MongoModel,
    {
        update.insert("updatedAt", now_ms());
        let result = self
            .collection::<T>()
            .update_one(filter, doc! { "$set": update })
            .upsert(true)
            .await?;
        Ok(result.upserted_id.is_some() || result.matched_count > 0)
    }

    pub async fn delete<T>(&self, filter: Document) -> mongodb::error::Result<bool>
    where
        T: MongoModel,
    {
        let result = self.collection::<T>().delete_one(filter).await?;
        Ok(result.deleted_count > 0)
    }

    pub async fn aggregate<T>(
        &self,
        pipeline: Vec<Document>,
    ) -> mongodb::error::Result<Vec<Document>>
    where
        T: MongoModel,
    {
        self.collection::<T>()
            .aggregate(pipeline)
            .await?
            .try_collect()
            .await
    }

    pub fn clear_cache(&self) {
        self.touched_collections.clear();
    }

    pub async fn ping(&self) -> mongodb::error::Result<f64> {
        let start = Instant::now();
        self.db.run_command(doc! { "ping": 1 }).await?;
        Ok(start.elapsed().as_secs_f64() * 1_000.0)
    }

    pub async fn list_collections(&self) -> mongodb::error::Result<Vec<String>> {
        self.db.list_collection_names().await
    }

    pub async fn status(&self, include_counts: bool) -> mongodb::error::Result<DatabaseStatus> {
        if !self.is_connected() {
            return Ok(DatabaseStatus {
                connected: false,
                db_name: self.db_name.clone(),
                ping: None,
                collections: Vec::new(),
                cached_collections: Vec::new(),
                counts: include_counts.then(Default::default),
            });
        }

        let collections = self.list_collections().await?;
        let mut cached_collections = self
            .touched_collections
            .iter()
            .map(|name| name.clone())
            .collect::<Vec<_>>();
        cached_collections.sort_unstable();

        let counts = if include_counts {
            let mut counts = std::collections::BTreeMap::new();
            for name in &collections {
                let count = self
                    .db
                    .collection::<Document>(name)
                    .count_documents(doc! {})
                    .await?;
                counts.insert(name.clone(), count);
            }
            Some(counts)
        } else {
            None
        };

        Ok(DatabaseStatus {
            connected: true,
            db_name: self.db_name.clone(),
            ping: Some(self.ping().await?),
            collections,
            cached_collections,
            counts,
        })
    }

    pub fn raw_collection<T>(&self, name: &str) -> Collection<T>
    where
        T: DeserializeOwned + Serialize + Send + Sync,
    {
        self.touched_collections.insert(name.to_owned());
        self.db.collection::<T>(name)
    }

    pub fn client(&self) -> &Client {
        &self.client
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn invalid_database_names_fail_before_opening_a_client() {
        for name in ["", "a.b", "with space", "a/b"] {
            assert!(Database::new("mongodb://127.0.0.1:1", name).await.is_err());
        }
    }
}
