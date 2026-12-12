//! VoiceChatUtilities (`src/equicordplugins/voiceChatUtils`, GPL-3.0-or-later):

use super::super::Root;
use super::super::context_menu::{Act, Entry, Row, SubRow, Target};
use dc_state::ChannelKind;
use gpui::Context;

const ID: &str = "VoiceChatUtilities";

fn on() -> bool {
    crate::plugins::on(ID)
}

impl Root {
    pub(in crate::ui) fn with_voice_chat_utilities_row(
        &self,
        mut items: Vec<Entry>,
        target: Target,
    ) -> Vec<Entry> {
        if !on() {
            return items;
        }
        let Target::Channel(channel_id) = target else {
            return items;
        };
        let Some(guild_id) = self.guild_of_channel(channel_id) else {
            return items;
        };
        let Some(known) = self.stores.guild(guild_id) else {
            return items;
        };
        let Some(ch) = known.channels.iter().find(|c| c.id == channel_id) else {
            return items;
        };
        if !matches!(ch.kind, ChannelKind::Voice | ChannelKind::Other(13)) {
            return items;
        }
        if self.stores.voice_members(guild_id, channel_id).is_empty() {
            return items;
        }
        items.push(Entry::Separator);
        items.push(Entry::Row(
            Row::new(Act::PluginVoiceTools, "Voice Tools").caret(),
        ));
        items
    }

    pub(in crate::ui) fn voice_tools_sub_rows(&self, target: Target) -> Vec<SubRow> {
        if !on() {
            return Vec::new();
        }
        if !matches!(target, Target::Channel(_)) {
            return Vec::new();
        }
        vec![SubRow {
            label: "Draft Member Mentions".to_owned(),
            ..SubRow::default()
        }]
    }

    pub(in crate::ui) fn voice_tools_run(
        &mut self,
        target: Target,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if !on() || index != 0 {
            return;
        }
        let Target::Channel(channel_id) = target else {
            return;
        };
        let Some(guild_id) = self.guild_of_channel(channel_id) else {
            return;
        };
        let me = self.stores.current_user.as_ref().map(|user| user.id);
        let mut members: Vec<_> = self
            .stores
            .voice_members(guild_id, channel_id)
            .into_iter()
            .map(|member| member.user_id)
            .filter(|id| Some(*id) != me)
            .collect();
        members.sort_unstable();
        members.dedup();
        if !members.is_empty() {
            let mentions: String = members
                .into_iter()
                .map(|user| format!("<@{user}> "))
                .collect();
            self.composer
                .update(cx, |editor, cx| editor.insert(&mentions, cx));
            cx.notify();
        }
    }
}
