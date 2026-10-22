use std::sync::Arc;

use reqwest::Client as HttpClient;

use crate::{
    components::ComponentRegistry,
    config::Config,
    cooldown::CooldownManager,
    database::Database,
    interactions::{
        auxiliary::{AutocompleteRegistry, ContextMenuRegistry, DirectMessageCommandRegistry},
        modals::ModalRegistry,
    },
    moderation::{BanManager, NoteHandler},
    permissions::PermissionManager,
    system::{
        tickets::TicketManager, translation::TranslateHandler, trust::TrustHandler,
        voice::VoiceStateManager,
    },
};

pub struct AppState {
    pub config: Config,
    pub database: Arc<Database>,
    pub cooldowns: CooldownManager,
    pub permissions: PermissionManager,
    pub bans: BanManager,
    pub notes: NoteHandler,
    pub tickets: TicketManager,
    pub translation: TranslateHandler,
    pub trust: TrustHandler,
    pub voice_states: VoiceStateManager,
    pub http: HttpClient,
    pub components: ComponentRegistry,
    pub modals: ModalRegistry,
    pub context_menus: ContextMenuRegistry,
    pub autocomplete: AutocompleteRegistry,
    pub direct_messages: DirectMessageCommandRegistry,
}

impl AppState {
    pub async fn new(config: Config) -> anyhow::Result<Arc<Self>> {
        let database = Arc::new(Database::new(&config.mongo_uri, &config.mongo_database).await?);

        Ok(Arc::new(Self {
            config,
            database,
            cooldowns: CooldownManager::default(),
            permissions: PermissionManager::default(),
            bans: BanManager::default(),
            notes: NoteHandler::default(),
            tickets: TicketManager::default(),
            translation: TranslateHandler::default(),
            trust: TrustHandler::default(),
            voice_states: VoiceStateManager::default(),
            http: HttpClient::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .build()?,
            components: ComponentRegistry::default(),
            modals: ModalRegistry::default(),
            context_menus: ContextMenuRegistry::default(),
            autocomplete: AutocompleteRegistry::default(),
            direct_messages: DirectMessageCommandRegistry::default(),
        }))
    }
}
