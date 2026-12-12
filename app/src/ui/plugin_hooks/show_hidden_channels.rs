use super::super::Root;
use crate::plugins::{self, State};
use dc_state::{Channel, ChannelKind, Guild, permissions};

const ID: &str = "ShowHiddenChannels";
const STAGE: ChannelKind = ChannelKind::Other(13);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    filter: i64,
    muted_style: bool,
}

fn shown_in(state: &State) -> Option<Shown> {
    if !state.is_on(ID) {
        return None;
    }
    Some(Shown {
        filter: state.value(ID, "channelFilter").as_i64().unwrap_or(0),
        muted_style: state.value(ID, "showMode").as_i64() == Some(1),
    })
}

fn shown() -> Option<Shown> {
    if plugins::bypassed() {
        return None;
    }
    plugins::with(shown_in)
}

fn hidden(guild: &Guild, channel: &Channel, me: permissions::Me) -> bool {
    channel.kind != ChannelKind::Category
        && (channel.is_obfuscated()
            || !permissions::can_in_channel(guild, channel, me, permissions::VIEW_CHANNEL))
}

fn passes(filter: i64, kind: ChannelKind, occupied: bool) -> bool {
    let vocal = matches!(kind, ChannelKind::Voice | STAGE);
    match filter {
        1 => vocal,
        2 => vocal && occupied,
        _ => true,
    }
}

impl Root {
    fn hidden_channel_passes(&self, guild: &Guild, channel: &Channel, shown: Shown) -> bool {
        let Some(me) = self.stores.me() else {
            return false;
        };
        let occupied = self
            .stores
            .voice_states
            .get(&guild.id)
            .is_some_and(|states| states.iter().any(|state| state.channel_id == channel.id));
        hidden(guild, channel, me) && passes(shown.filter, channel.kind, occupied)
    }

    pub(in crate::ui) fn hidden_channel_listed(&self, guild: &Guild, channel: &Channel) -> bool {
        let Some(shown) = shown() else {
            return false;
        };
        if channel.kind == ChannelKind::Category {
            return guild.channels.iter().any(|child| {
                child.parent_id == Some(channel.id)
                    && self.hidden_channel_passes(guild, child, shown)
            });
        }
        self.hidden_channel_passes(guild, channel, shown)
    }

    pub(in crate::ui) fn hidden_channel_muted_style(&self, channel: &Channel) -> Option<bool> {
        let shown = shown()?;
        let guild = self.current_guild()?;
        self.hidden_channel_passes(guild, channel, shown)
            .then_some(shown.muted_style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_filter_and_style_follow_the_settings() {
        let mut state = State::default();
        assert_eq!(shown_in(&state), None);
        state.set_enabled(ID, true);
        assert_eq!(
            shown_in(&state),
            Some(Shown {
                filter: 0,
                muted_style: false
            })
        );
        assert!(state.set_value(ID, "channelFilter", &json!(2)));
        assert!(state.set_value(ID, "showMode", &json!(1)));
        assert_eq!(
            shown_in(&state),
            Some(Shown {
                filter: 2,
                muted_style: true
            })
        );
        assert!(passes(0, ChannelKind::Text, false));
        assert!(!passes(1, ChannelKind::Text, false));
        assert!(passes(1, STAGE, false));
        assert!(!passes(2, ChannelKind::Voice, false));
        assert!(passes(2, ChannelKind::Voice, true));
    }
}
