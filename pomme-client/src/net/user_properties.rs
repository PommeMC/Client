//! The account flags vanilla reads from `UserApiService.fetchProperties`
//! (`/player/attributes`) at launch.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::chat_security::{fetch_json, http_client};

const PLAYER_ATTRIBUTES_URL: &str = "https://api.minecraftservices.com/player/attributes";

static PROFANITY_FILTER: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);

/// `Minecraft.isTextFilteringEnabled`: the account's profanity filter, off
/// until (and unless) the attributes load.
pub fn text_filtering_enabled() -> bool {
    PROFANITY_FILTER.load(Ordering::Relaxed)
}

/// Loads the flags once per run; a failed load is tried again on the next
/// connection.
pub async fn load(access_token: &str) {
    if LOADED.load(Ordering::Relaxed) {
        return;
    }
    let response = async {
        fetch_json::<Value>(
            http_client()?
                .get(PLAYER_ATTRIBUTES_URL)
                .bearer_auth(access_token),
            "player attributes",
        )
        .await
    }
    .await;
    match response {
        Ok(value) => {
            PROFANITY_FILTER.store(profanity_filter_on(&value), Ordering::Relaxed);
            LOADED.store(true, Ordering::Relaxed);
        }
        Err(error) => tracing::warn!("Could not load the account's flags: {error}"),
    }
}

fn profanity_filter_on(attributes: &Value) -> bool {
    attributes
        .pointer("/profanityFilterPreferences/profanityFilterOn")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_flag_reads_from_the_preferences() {
        let on: Value =
            serde_json::json!({"profanityFilterPreferences": {"profanityFilterOn": true}});
        let off: Value =
            serde_json::json!({"profanityFilterPreferences": {"profanityFilterOn": false}});
        assert!(profanity_filter_on(&on));
        assert!(!profanity_filter_on(&off));
        assert!(!profanity_filter_on(&serde_json::json!({"privileges": {}})));
    }
}
