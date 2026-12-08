use super::*;

/// Mutable translation values scoped to one connection and its reconfiguration.
#[derive(Default)]
pub(super) struct SessionState {
    /// Legacy dimension keys in wire registry-id order.
    ///
    /// TODO: a reconfiguration whose registry data omits dimension_type keeps
    /// the previous list (as `config_sequence` keeps the previous
    /// `RegistryHolder`).
    pub(super) dimension_types: Vec<String>,
    /// Entities whose wire inserted no field where 26.3 has one, by id: the
    /// index from which theirs sit one lower (see
    /// `Translation::record_index_lift`).
    pub(super) index_lifts: std::collections::HashMap<u32, u8>,
    /// TNT minecarts, whose wire primes them with event 10 where 26.2 sends
    /// 70.
    pub(super) tnt_minecarts: std::collections::HashSet<u32>,
    /// Minecarts whose wire syncs the custom display block as a state id at
    /// 11 and a flag at 13 (before 1.21.5), by id.
    pub(super) legacy_minecarts: std::collections::HashMap<u32, LegacyMinecartDisplay>,
}

/// The two values a pre-1.21.5 minecart shows its custom block with.
#[derive(Clone, Copy, Default)]
pub(super) struct LegacyMinecartDisplay {
    pub(super) block: u32,
    pub(super) custom: bool,
}

impl LegacyMinecartDisplay {
    /// The `OPTIONAL_BLOCK_STATE` id 1.21.5 syncs instead: 0 for none.
    pub(super) fn optional_state(self) -> u32 {
        if self.custom { self.block } else { 0 }
    }
}

impl SessionState {
    /// Drops what the session tracks for `entity`.
    pub(super) fn forget_entity(&mut self, entity: u32) {
        self.index_lifts.remove(&entity);
        self.tnt_minecarts.remove(&entity);
        self.legacy_minecarts.remove(&entity);
    }

    /// Drops what the session tracks for every entity.
    pub(super) fn forget_entities(&mut self) {
        self.index_lifts.clear();
        self.tnt_minecarts.clear();
        self.legacy_minecarts.clear();
    }
}

/// Connection-owned state paired with shared immutable protocol tables.
pub struct TranslationSession {
    tables: &'static Translation,
    // Inbound and outbound paths borrow the session across async operations.
    // Guards protect only synchronous rewrites and never cross an await.
    state: Mutex<SessionState>,
}

impl std::ops::Deref for TranslationSession {
    type Target = Translation;

    /// Exposes stateless operations and immutable registry remaps.
    fn deref(&self) -> &Self::Target {
        self.tables
    }
}

impl TranslationSession {
    /// Starts a connection with empty state and cached protocol tables.
    pub(crate) fn for_protocol(protocol: i32) -> Option<Self> {
        Some(Self {
            tables: cached(protocol)?,
            state: Mutex::default(),
        })
    }

    /// Splits a legacy login's registries into native configuration packets.
    pub fn split_login_registries(&self, raw: &[u8]) -> Option<Vec<Box<[u8]>>> {
        self.tables
            .split_login_registries_with_state(raw, &mut self.state.lock().unwrap())
    }

    /// Translates configuration frames and captures this connection's
    /// dimensions.
    pub fn translate_config_frame(&self, raw: Box<[u8]>) -> Vec<Box<[u8]>> {
        self.tables
            .translate_config_frame_with_state(raw, &mut self.state.lock().unwrap())
    }

    /// Translates a game frame using this connection's mutable state.
    pub fn translate_game_frame(&self, raw: Box<[u8]>) -> Option<Box<[u8]>> {
        self.tables
            .translate_game_frame_with_state(raw, &mut self.state.lock().unwrap())
    }

    /// Translates an outbound game frame into the wire version's frames.
    pub fn translate_outbound_game_frame(&self, frame: Vec<u8>) -> Vec<Vec<u8>> {
        self.tables.translate_outbound_game_frame(frame)
    }
}
