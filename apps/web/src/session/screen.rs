use std::rc::Rc;
use std::time::Duration;

use chrono::Utc;
use commy_core::{ChannelId, ServerId};
use commy_view::liveness::BEAT;
use serde_json::{json, Value};

use super::{parse, Args, Session};
use crate::client::ScreenFate;
use crate::rt::spawn_local;

const SCREEN_CHECK: Duration = Duration::from_secs(2);
const NEEDS_VOICE_ELSEWHERE: &str = "Join this room on your phone or computer first.";

impl Session {
    pub(super) fn room_here(&self, server: ServerId) -> Option<ChannelId> {
        self.voice_here(server).map(|(channel, _)| channel).or_else(|| self.client.borrow().screen_room(server))
    }

    pub(super) async fn screen_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        match cmd {
            "set_screen_room" => {
                let channel: Option<ChannelId> = args.channel_id.as_ref().map(|c| parse(Some(c), "channel")).transpose()?;
                match channel {
                    Some(channel) => self.sit_as_screen(server, channel).await?,
                    None => self.drop_screen(),
                }
                Ok(Value::Null)
            }
            "take_picture_back" => {
                let seat = self.seat_here(server).ok_or("join a voice channel in this server first")?;
                let node = self.node_bytes().ok_or("Still connecting. Try again in a moment.")?;
                let payload = self.client.borrow().picture_back(server, &node, seat).ok_or("Your servers are not unlocked yet")?;
                self.send_voice(server, &payload).await;
                self.emit("server-event", json!(server.to_string()));
                Ok(Value::Null)
            }
            _ => Err(format!("{cmd} is not available in the web app yet")),
        }
    }

    async fn sit_as_screen(self: &Rc<Self>, server: ServerId, channel: ChannelId) -> Result<(), String> {
        let ours = self.node_hex().ok_or("Still connecting. Try again in a moment.")?;
        if self.voice_here(server).is_some() || !self.client.borrow().can_screen(server, channel, &ours) {
            return Err(NEEDS_VOICE_ELSEWHERE.into());
        }
        if self.voice_link_open() {
            self.leave_room().await;
        }
        let before = self.client.borrow().set_screen(Some((server, channel)));
        if let Some((old, _)) = before.filter(|(old, _)| *old != server) {
            self.say_screen(old);
        }
        self.say_screen(server);
        self.emit("server-event", json!(server.to_string()));
        if before != Some((server, channel)) {
            spawn_local(self.clone().keep_screen(server, channel));
        }
        Ok(())
    }

    pub(super) fn drop_screen(&self) {
        let Some((server, _)) = self.client.borrow().set_screen(None) else { return };
        self.say_screen(server);
        self.emit("server-event", json!(server.to_string()));
    }

    fn say_screen(&self, server: ServerId) {
        let Some(node) = self.node_bytes() else { return };
        let seat = self.seat_here(server);
        let device = self.client.borrow().device_payload(server, &node, seat);
        if let Some(payload) = device {
            self.publish(server, &payload);
        }
    }

    async fn keep_screen(self: Rc<Self>, server: ServerId, channel: ChannelId) {
        let mut since_beat = Duration::ZERO;
        loop {
            n0_future::time::sleep(SCREEN_CHECK).await;
            if self.client.borrow().screen_place() != Some((server, channel)) {
                return;
            }
            let Some(ours) = self.node_hex() else { continue };
            let fate = self.client.borrow().screen_fate(server, channel, &ours, Utc::now().timestamp_millis());
            let (why, room) = match fate {
                ScreenFate::Kept => {
                    since_beat += SCREEN_CHECK;
                    if since_beat >= BEAT {
                        since_beat = Duration::ZERO;
                        self.say_screen(server);
                    }
                    continue;
                }
                ScreenFate::Left => ("left", None),
                ScreenFate::Moved(room) => ("moved", Some(room)),
                ScreenFate::Taken => ("taken", None),
            };
            self.drop_screen();
            self.emit("screen-ended", json!({ "server": server.to_string(), "channel": channel.to_string(), "why": why, "room": room.map(|room| room.to_string()) }));
            return;
        }
    }
}
