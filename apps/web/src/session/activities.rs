use std::rc::Rc;

use chrono::Utc;
use commy_core::{Action, CallActivity, ServerEvent, ServerId};
use commy_view::activities::{self, VoiceSeen};
use serde_json::{json, Value};

use super::{parse, to_json, Args, Session};
use crate::rt::spawn_local;

impl Session {
    pub(super) async fn activity_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        if server == commy_core::ids::CALL_SERVER {
            let step = match cmd {
                "set_activity" => CallActivity::Set { activity: args.activity },
                "send_activity_input" => CallActivity::input(args.seq.ok_or("missing input number")?, args.input.ok_or("missing input")?),
                "send_activity_queue" => CallActivity::Queue { seq: args.seq.ok_or("missing input number")?, change: args.change.ok_or("missing queue change")? },
                _ => return Err(activities::NOT_IN_A_CALL.into()),
            };
            return self.call_activity(step).await;
        }
        let channel = self.room_here(server).ok_or("join a voice channel in this server first")?;
        match cmd {
            "set_activity" => {
                let activity = args.activity;
                let payload = self.client.borrow().act(server, |state, me, _, _| activities::set(state, me.user, channel, activity, Utc::now()))?;
                self.publish(server, &payload);
                self.tell_neighbors(server, &payload).await;
                self.emit("server-event", json!(server.to_string()));
                Ok(Value::Null)
            }
            "set_media_watch" => {
                let watch = args.watch;
                let payload = self.client.borrow().act(server, |state, me, _, _| activities::set_media(state, me.user, channel, watch, Utc::now()))?;
                self.publish(server, &payload);
                self.tell_neighbors(server, &payload).await;
                self.emit("server-event", json!(server.to_string()));
                Ok(Value::Null)
            }
            "send_activity_input" => {
                let seq = args.seq.ok_or("missing input number")?;
                let input = args.input.ok_or("missing input")?;
                let payload = self.client.borrow().act(server, |state, me, _, _| activities::input(state, me.user, channel, seq, input, Utc::now()))?;
                self.publish(server, &payload);
                self.tell_neighbors(server, &payload).await;
                Ok(Value::Null)
            }
            "set_channel_autoplay" => {
                let on = args.on.ok_or("missing auto-play choice")?;
                let payload = self.client.borrow().act(server, |state, me, _, _| activities::autoplay_set(state, me.user, channel, on, Utc::now()))?;
                self.publish(server, &payload);
                self.tell_neighbors(server, &payload).await;
                self.emit("server-event", json!(server.to_string()));
                Ok(Value::Null)
            }
            "send_activity_queue" => {
                let seq = args.seq.ok_or("missing input number")?;
                let change = args.change.ok_or("missing queue change")?;
                let payload = self.client.borrow().act(server, |state, me, _, _| activities::queue(state, me.user, channel, seq, change, Utc::now()))?;
                self.publish(server, &payload);
                self.tell_neighbors(server, &payload).await;
                Ok(Value::Null)
            }
            _ => Err(format!("{cmd} is not available in the web app yet")),
        }
    }

    pub(super) fn hear_activity(&self, server: ServerId, event: &ServerEvent, action: Option<Action>) -> bool {
        if !matches!(event, ServerEvent::ActivityInput { .. } | ServerEvent::ActivityQueue { .. }) {
            return false;
        }
        let Some(channel) = self.room_here(server) else { return true };
        if !self.client.borrow().admits(server, event, action) {
            return true;
        }
        self.client.borrow().hear_activity_step(server, event);
        let heard = self.read_state(server, |state, _| Ok(activities::heard_input(state, channel, event))).ok().flatten();
        if let Some(view) = heard.and_then(|view| to_json(&view).ok()) {
            self.emit("activity-input", view);
        }
        true
    }

    pub(super) fn voice_before(&self, server: ServerId, event: &ServerEvent) -> Option<(VoiceSeen, ServerEvent)> {
        let user = activities::voice_subject(event)?;
        let before = self.read_state(server, |state, _| Ok(activities::voice_seen(state, user))).ok()?;
        Some((before, event.clone()))
    }

    pub(super) fn hand_over_runs(self: &Rc<Self>, server: ServerId, heard: Option<(VoiceSeen, ServerEvent)>) {
        let Some((before, heard)) = heard else { return };
        let Ok(payloads) = self.client.borrow().act_all(server, |state, me| Ok(activities::runs_to_hand_over(state, me.user, before, &heard))) else { return };
        for payload in payloads {
            self.publish(server, &payload);
            let this = self.clone();
            spawn_local(async move { this.tell_neighbors(server, &payload).await });
        }
    }
}
