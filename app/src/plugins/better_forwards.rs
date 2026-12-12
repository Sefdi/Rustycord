//! BetterForwards' `forward_only` (Equicord `src/equicordplugins/betterForwards/index.tsx`, GPL-3.0-or-later): the
//! attachments and embeds a forward keeps, waiting here by the send's nonce until `net.rs` builds that send's
//! `message_reference` (`forward_only: {attachment_ids, embed_indices}`, as module 138399 sends `forwardOptions`).

use std::collections::HashMap;
use std::sync::Mutex;

/// The attachment ids and embed indices a forward keeps.
type Kept = (Vec<String>, Vec<usize>);

static FORWARD_ONLY: Mutex<Option<HashMap<String, Kept>>> = Mutex::new(None);

/// Keeps the choice for the send with this nonce.
pub(crate) fn set(nonce: &str, attachment_ids: Vec<String>, embed_indices: Vec<usize>) {
    FORWARD_ONLY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(nonce.to_owned(), (attachment_ids, embed_indices));
}

/// The choice of the send with this nonce, once.
pub(crate) fn take(nonce: &str) -> Option<(Vec<String>, Vec<usize>)> {
    FORWARD_ONLY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()?
        .remove(nonce)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_choices_can_be_taken_once_by_nonce() {
        set("n1", vec!["0".into()], vec![]);
        assert_eq!(take("n1"), Some((vec!["0".to_owned()], vec![])));
        assert_eq!(take("n1"), None);
    }
}
