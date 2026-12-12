//! RepeatMessages (Equicord `src/equicordplugins/repeatMessages`, GPL-3.0-or-later):

use super::super::Root;
use crate::plugins::State;
use dc_state::Message;
use gpui::Context;

const ID: &str = "RepeatMessages";

fn on_in(state: &State) -> bool {
    state.is_on(ID)
}

pub(in crate::ui) fn on() -> bool {
    !crate::plugins::bypassed() && crate::plugins::with(on_in)
}

fn repeat_content(message: &Message) -> String {
    if !message.content.trim().is_empty() {
        message
            .content
            .replace("<@", "<@\u{200b}")
            .replace("@everyone", "@\u{200b}everyone")
            .replace("@here", "@\u{200b}here")
    } else {
        message
            .attachments
            .iter()
            .map(|attachment| attachment.url.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Root {
    pub(in crate::ui) fn repeat_message(
        &mut self,
        message: &Message,
        reply: bool,
        cx: &mut Context<Self>,
    ) {
        if !on() {
            return;
        }
        let content = repeat_content(message);
        if content.trim().is_empty() {
            return;
        }
        let composer = if let Some(side) = self
            .thread_side
            .as_mut()
            .filter(|side| side.channel == message.channel_id)
        {
            if reply {
                side.draft.replying = Some(message.clone());
                side.draft.reply_ping = false;
            }
            &side.composer
        } else if self.channel == Some(message.channel_id) {
            if reply {
                self.replying = Some(message.clone());
                self.reply_ping = false;
            }
            &self.composer
        } else {
            return;
        };
        composer.update(cx, |editor, cx| editor.insert(&content, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn copies_the_text_without_active_mentions() {
        let mut state = State::default();
        assert!(!on_in(&state));
        state.set_enabled(ID, true);
        assert!(on_in(&state));

        let payload = json!({
            "id": "55",
            "channel_id": "77",
            "content": "ping <@1>",
            "timestamp": "2025-01-01T00:00:00Z",
            "author": {"id": "9", "username": "bob"},
            "attachments": [],
            "embeds": [],
            "mentions": [],
            "mention_roles": []
        });
        let message = Message::from_value(&payload).expect("message");
        assert_eq!(repeat_content(&message), "ping <@\u{200b}1>");
    }
}
