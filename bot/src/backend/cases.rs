//! MongoDB-backed moderation case services.

use std::sync::Arc;

use anyhow::{Result, bail};
use futures::TryStreamExt;
use mongodb::{
    bson::{Document, doc, oid::ObjectId},
    options::ReturnDocument,
};

use crate::{
    database::{
        Database,
        models::{CaseDocument, CaseType},
    },
    utils::now_ms,
};

#[derive(Clone, Debug, Default)]
pub struct CaseQuery {
    pub guild_id: Option<String>,
    pub user_id: Option<String>,
    pub moderator_id: Option<String>,
    pub case_type: Option<CaseType>,
    pub case_id: Option<String>,
}

/// Complete validated input for a moderation case write.
#[derive(Clone, Debug)]
pub struct CaseInput {
    pub user_id: String,
    pub moderator_id: String,
    pub case_type: CaseType,
    pub reason: String,
    pub metadata: Option<Document>,
}

#[derive(Clone)]
pub struct CaseBackend {
    database: Arc<Database>,
}

impl CaseBackend {
    #[must_use]
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    fn generate_case_id() -> String {
        format!("CASE-{}", ObjectId::new().to_hex())
    }

    fn assert_reason(reason: &str) -> Result<()> {
        crate::utils::validation::reason(reason).map(|_| ())
    }

    fn assert_case_id(case_id: &str) -> Result<()> {
        crate::utils::validation::non_empty_text(case_id, "Case ID", 100).map(|_| ())
    }

    pub async fn create(&self, input: CaseInput) -> Result<CaseDocument> {
        let CaseInput {
            user_id,
            moderator_id,
            case_type,
            reason,
            metadata,
        } = input;
        Self::assert_reason(&reason)?;
        crate::utils::validation::discord_id(&user_id, "User ID")?;
        crate::utils::validation::discord_id(&moderator_id, "Moderator ID")?;
        let now = now_ms();

        let mut metadata = metadata.unwrap_or_default();
        metadata.insert("caseId", Self::generate_case_id());

        let record = CaseDocument {
            id: ObjectId::new(),
            timestamp: None,
            created_at: now,
            updated_at: now,
            user_id,
            moderator_id,
            case_type,
            reason,
            metadata: Some(metadata),
        };

        self.database.add(record).await.map_err(Into::into)
    }

    pub async fn list(&self, query: &CaseQuery) -> Result<Vec<CaseDocument>> {
        let mut filter = Document::new();
        if let Some(guild_id) = &query.guild_id {
            filter.insert("metadata.guildId", guild_id);
        }
        if let Some(case_id) = &query.case_id {
            filter.insert("metadata.caseId", case_id);
        }
        if let Some(user_id) = &query.user_id {
            filter.insert("userId", user_id);
        }
        if let Some(moderator_id) = &query.moderator_id {
            filter.insert("moderatorId", moderator_id);
        }
        if let Some(case_type) = query.case_type {
            filter.insert("type", case_type.to_string());
        }

        Ok(self
            .database
            .raw_collection::<CaseDocument>("cases")
            .find(filter)
            .sort(doc! { "createdAt": -1, "_id": -1 })
            .limit(500)
            .await?
            .try_collect()
            .await?)
    }

    pub async fn find_by_case_id(&self, case_id: &str) -> Result<Option<CaseDocument>> {
        Self::assert_case_id(case_id)?;
        Ok(self
            .database
            .find_one::<CaseDocument>(doc! { "metadata.caseId": case_id })
            .await?)
    }

    pub async fn update_by_id(&self, id: ObjectId, update: Document) -> Result<bool> {
        self.database
            .update::<CaseDocument>(doc! { "_id": id }, update)
            .await
            .map_err(Into::into)
    }

    pub async fn delete_by_id(&self, id: ObjectId) -> Result<bool> {
        self.database
            .delete::<CaseDocument>(doc! { "_id": id })
            .await
            .map_err(Into::into)
    }

    pub async fn upsert(&self, case_id: &str, input: CaseInput) -> Result<CaseDocument> {
        let CaseInput {
            user_id,
            moderator_id,
            case_type,
            reason,
            metadata,
        } = input;
        Self::assert_case_id(case_id)?;
        Self::assert_reason(&reason)?;
        crate::utils::validation::discord_id(&user_id, "User ID")?;
        crate::utils::validation::discord_id(&moderator_id, "Moderator ID")?;
        let now = now_ms();

        let mut fields = doc! {
            "userId": user_id, "moderatorId": moderator_id,
            "type": case_type.to_string(), "reason": reason.trim(),
            "updatedAt": now, "metadata.caseId": case_id,
        };
        if let Some(metadata) = metadata {
            for (key, value) in metadata {
                anyhow::ensure!(
                    !key.is_empty() && !key.contains('.') && !key.starts_with('$'),
                    "Invalid metadata key."
                );
                if key != "caseId" {
                    fields.insert(format!("metadata.{key}"), value);
                }
            }
        }
        self.database
            .raw_collection::<CaseDocument>("cases")
            .find_one_and_update(
                doc! { "metadata.caseId": case_id },
                doc! {
                    "$set": fields, "$setOnInsert": { "_id": ObjectId::new(), "createdAt": now },
                },
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Case upsert returned no document."))
    }
}

#[derive(Clone)]
pub struct WarnCaseBackend {
    backend: CaseBackend,
    guild_id: String,
}

impl WarnCaseBackend {
    #[must_use]
    pub fn new(database: Arc<Database>, guild_id: impl Into<String>) -> Self {
        Self {
            backend: CaseBackend::new(database),
            guild_id: guild_id.into(),
        }
    }

    pub async fn create(
        &self,
        user_id: &str,
        moderator_id: &str,
        reason: &str,
    ) -> Result<CaseDocument> {
        self.backend
            .create(CaseInput {
                user_id: user_id.to_owned(),
                moderator_id: moderator_id.to_owned(),
                case_type: CaseType::Warn,
                reason: reason.to_owned(),
                metadata: Some(doc! { "guildId": &self.guild_id }),
            })
            .await
    }

    pub async fn list(&self, user_id: &str) -> Result<Vec<CaseDocument>> {
        if user_id.is_empty() {
            bail!("userId required.");
        }
        self.backend
            .list(&CaseQuery {
                guild_id: Some(self.guild_id.clone()),
                user_id: Some(user_id.to_owned()),
                case_type: Some(CaseType::Warn),
                ..CaseQuery::default()
            })
            .await
    }

    pub async fn list_page(&self, user_id: &str, page: u64) -> Result<Vec<CaseDocument>> {
        anyhow::ensure!((1..=100_000).contains(&page), "Invalid history page.");
        Ok(self
            .backend
            .database
            .raw_collection::<CaseDocument>("cases")
            .find(doc! {
                "userId": user_id, "type": "WARN", "metadata.guildId": &self.guild_id,
            })
            .sort(doc! { "createdAt": -1, "_id": -1 })
            .skip((page - 1) * 20)
            .limit(20)
            .await?
            .try_collect()
            .await?)
    }

    pub async fn find_by_case_id(&self, case_id: &str) -> Result<Option<CaseDocument>> {
        CaseBackend::assert_case_id(case_id)?;
        Ok(self
            .backend
            .database
            .find_one::<CaseDocument>(doc! {
                "metadata.caseId": case_id, "metadata.guildId": &self.guild_id, "type": "WARN"
            })
            .await?)
    }

    pub async fn edit(&self, case_id: &str, new_reason: &str) -> Result<bool> {
        CaseBackend::assert_case_id(case_id)?;
        let new_reason = crate::utils::validation::reason(new_reason)?;
        Ok(self
            .backend
            .database
            .update::<CaseDocument>(
                doc! {
                    "metadata.caseId": case_id, "metadata.guildId": &self.guild_id, "type": "WARN",
                },
                doc! { "reason": new_reason },
            )
            .await?)
    }

    pub async fn remove(&self, case_id: &str) -> Result<bool> {
        CaseBackend::assert_case_id(case_id)?;
        Ok(self
            .backend
            .database
            .delete::<CaseDocument>(doc! {
                "metadata.caseId": case_id, "metadata.guildId": &self.guild_id, "type": "WARN",
            })
            .await?)
    }
}
