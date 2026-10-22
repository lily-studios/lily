//! Run only against an isolated MongoDB instance: LILY_TEST_MONGO_URI=... cargo test --test database -- --ignored.
use lily_v2::{
    backend::{CaseBackend, CaseInput, WarnCaseBackend},
    database::{
        Database,
        models::{CaseDocument, CaseType},
    },
};
use mongodb::bson::{doc, oid::ObjectId};
use std::sync::Arc;

#[tokio::test]
#[ignore = "requires LILY_TEST_MONGO_URI pointing to an isolated test MongoDB"]
async fn concurrent_case_writes_preserve_metadata_and_guild_boundaries() -> anyhow::Result<()> {
    let uri = std::env::var("LILY_TEST_MONGO_URI")?;
    let name = format!("lily_test_{}", ObjectId::new().to_hex());
    let database = Arc::new(Database::new(&uri, &name).await?);
    database.connect().await?;
    let first = WarnCaseBackend::new(Arc::clone(&database), "100");
    let second = WarnCaseBackend::new(Arc::clone(&database), "200");
    let warning = first.create("300", "400", "original reason").await?;
    let id = warning
        .metadata
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Missing metadata"))?
        .get_str("caseId")?;
    assert_eq!(first.list_page("300", 1).await?.len(), 1);
    assert!(second.list_page("300", 1).await?.is_empty());
    assert!(!second.edit(id, "cross-guild edit").await?);
    assert!(!second.remove(id).await?);
    assert!(first.edit(id, "original reason").await?);
    let mut writes = Vec::new();
    for index in 0..12 {
        let backend = CaseBackend::new(Arc::clone(&database));
        writes.push(tokio::spawn(async move {
            let key = format!("worker{index}");
            let mut metadata = doc! { "guildId": "100" };
            metadata.insert(key, index);
            backend
                .upsert(
                    "atomic-shared-case",
                    CaseInput {
                        user_id: "300".into(),
                        moderator_id: "400".into(),
                        case_type: CaseType::Warn,
                        reason: "concurrent upsert".into(),
                        metadata: Some(metadata),
                    },
                )
                .await
        }));
    }
    for write in writes {
        write.await??;
    }
    let backend = CaseBackend::new(Arc::clone(&database));
    let case = backend
        .find_by_case_id("atomic-shared-case")
        .await?
        .ok_or_else(|| anyhow::anyhow!("Case missing"))?;
    let metadata = case
        .metadata
        .ok_or_else(|| anyhow::anyhow!("Metadata missing"))?;
    for index in 0..12 {
        assert_eq!(metadata.get_i32(format!("worker{index}")).ok(), Some(index));
    }
    let matches = database
        .get::<CaseDocument>(doc! { "metadata.caseId": "atomic-shared-case" })
        .await?;
    assert_eq!(matches.len(), 1);
    database.client().database(&name).drop().await?;
    database.disconnect().await?;
    Ok(())
}
