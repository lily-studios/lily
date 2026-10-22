//! MongoDB document models retained from the TypeScript project.

use mongodb::bson::{Document, oid::ObjectId};
use serde::{Deserialize, Serialize};

pub trait MongoModel:
    Serialize + for<'de> Deserialize<'de> + Send + Sync + Unpin + Clone + std::fmt::Debug + 'static
{
    const COLLECTION: &'static str;

    fn id(&self) -> ObjectId;
    fn set_id(&mut self, id: ObjectId);
    fn set_created_at(&mut self, timestamp: i64);
    fn set_updated_at(&mut self, timestamp: i64);
}

macro_rules! impl_model {
    ($ty:ty, $collection:literal) => {
        impl MongoModel for $ty {
            const COLLECTION: &'static str = $collection;

            fn id(&self) -> ObjectId {
                self.id
            }

            fn set_id(&mut self, id: ObjectId) {
                self.id = id;
            }

            fn set_created_at(&mut self, timestamp: i64) {
                self.created_at = timestamp;
            }

            fn set_updated_at(&mut self, timestamp: i64) {
                self.updated_at = timestamp;
            }
        }
    };
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDocument {
    pub last_message_at: i64,
    pub streak: i64,
    pub voice_start_at: Option<i64>,
    pub last_decay_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelDocument {
    #[serde(rename = "_id")]
    pub id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub user_id: String,
    pub xp: f64,
    pub level: i64,
    pub total_xp: f64,
    pub multiplier: f64,
    pub debt: f64,
    pub prestige: i64,
    pub activity: ActivityDocument,
    pub last_updated: i64,
}
impl_model!(LevelDocument, "levels");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDocument {
    #[serde(rename = "_id")]
    pub id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
}
impl_model!(UserDocument, "users");

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum CaseType {
    Note,
    Warn,
    Mute,
    Unmute,
    Kick,
    Ban,
    Unban,
}

impl std::fmt::Display for CaseType {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Note => "NOTE",
            Self::Warn => "WARN",
            Self::Mute => "MUTE",
            Self::Unmute => "UNMUTE",
            Self::Kick => "KICK",
            Self::Ban => "BAN",
            Self::Unban => "UNBAN",
        };
        formatter.write_str(name)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseDocument {
    #[serde(rename = "_id")]
    pub id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub user_id: String,
    pub moderator_id: String,
    #[serde(rename = "type")]
    pub case_type: CaseType,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Document>,
}
impl_model!(CaseDocument, "cases");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteDocument {
    #[serde(rename = "_id")]
    pub object_id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub id: String,
    pub user_id: String,
    pub author_id: String,
    pub note: String,
}

impl MongoModel for NoteDocument {
    const COLLECTION: &'static str = "notes";

    fn id(&self) -> ObjectId {
        self.object_id
    }
    fn set_id(&mut self, id: ObjectId) {
        self.object_id = id;
    }
    fn set_created_at(&mut self, timestamp: i64) {
        self.created_at = timestamp;
    }
    fn set_updated_at(&mut self, timestamp: i64) {
        self.updated_at = timestamp;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustDocument {
    #[serde(rename = "_id")]
    pub id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub user_id: String,
    pub score: f64,
    pub level: i64,
}
impl_model!(TrustDocument, "trust");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogDocument {
    #[serde(rename = "_id")]
    pub object_id: ObjectId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub id: String,
    pub action: String,
    pub executor_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Document>,
}

impl MongoModel for AuditLogDocument {
    const COLLECTION: &'static str = "audit_logs";

    fn id(&self) -> ObjectId {
        self.object_id
    }
    fn set_id(&mut self, id: ObjectId) {
        self.object_id = id;
    }
    fn set_created_at(&mut self, timestamp: i64) {
        self.created_at = timestamp;
    }
    fn set_updated_at(&mut self, timestamp: i64) {
        self.updated_at = timestamp;
    }
}
