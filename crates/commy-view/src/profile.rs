use commy_core::user::{
    clean_pronouns, is_emoji_like, rich_text_fits, valid_avatar_border, valid_card_effect, valid_status_emoji, MAX_ABOUT_CHARS, MAX_PRONOUNS_CHARS,
    MAX_PROFILE_EMOJIS, MAX_STATUS_CHARS,
};
use commy_core::{Avatar, Presence, UserProfile};

use crate::act::Act;
use crate::manage::{SERVER_AVATAR_INVALID, SERVER_IMAGE_INVALID};
use crate::pictures::{is_jpeg_or_png, is_profile_picture, is_server_picture, MAX_SERVER_IMAGE_BYTES};

const MAX_DISPLAY_NAME_BYTES: usize = 64;
pub const MAX_USERNAME_BYTES: usize = 32;
pub const USERNAME_INVALID: &str = "username must be 1 to 32 characters";

pub struct ProfileEdit {
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub custom_status: Option<String>,
    pub presence: Presence,
    pub status_emoji: Option<Option<String>>,
}

pub fn presence(raw: &str) -> Act<Presence> {
    serde_json::from_value(serde_json::json!(raw)).map_err(|_| "invalid presence".to_string())
}

pub fn status_emoji(raw: Option<String>) -> Act<Option<Option<String>>> {
    match raw.map(|e| e.trim().to_string()) {
        None => Ok(None),
        Some(e) if e.is_empty() => Ok(Some(None)),
        Some(e) if valid_status_emoji(&e) => Ok(Some(Some(e))),
        Some(_) => Err("status emoji must be a single emoji".into()),
    }
}

pub fn status_text(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && rich_text_fits(s, MAX_STATUS_CHARS))
}

pub fn username(raw: &str) -> Act<String> {
    let visible_words = raw.split_whitespace().map(|word| word.chars().filter(|c| !c.is_control()).collect::<String>());
    let name = visible_words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.len() > MAX_USERNAME_BYTES {
        return Err(USERNAME_INVALID.into());
    }
    Ok(name)
}

pub fn new_username(raw: Option<String>) -> Act<Option<String>> {
    raw.as_deref().map(username).transpose()
}

pub fn display_name(raw: Option<String>) -> Option<String> {
    status_text(raw).filter(|name| name.len() <= MAX_DISPLAY_NAME_BYTES)
}

pub struct ProfileLook {
    pub avatar_border: Option<String>,
    pub card_effect: Option<String>,
}

pub fn look(avatar_border: Option<&str>, card_effect: Option<&str>) -> Act<ProfileLook> {
    let pick = |raw: Option<&str>, valid: fn(&str) -> bool, what: &str| match raw.map(str::trim).filter(|r| !r.is_empty()) {
        None => Ok(None),
        Some(name) if valid(name) => Ok(Some(name.to_string())),
        Some(_) => Err(format!("unknown {what}")),
    };
    Ok(ProfileLook {
        avatar_border: pick(avatar_border, valid_avatar_border, "avatar border")?,
        card_effect: pick(card_effect, valid_card_effect, "profile effect")?,
    })
}

pub fn apply_look(profile: &mut UserProfile, look: ProfileLook) {
    profile.avatar_border = look.avatar_border;
    profile.card_effect = look.card_effect;
}

pub fn about(raw: &str) -> Act<String> {
    let about = raw.trim().to_string();
    if !rich_text_fits(&about, MAX_ABOUT_CHARS) {
        return Err(format!("About Me can be up to {MAX_ABOUT_CHARS} characters and {MAX_PROFILE_EMOJIS} custom emojis"));
    }
    Ok(about)
}

pub fn apply_edit(profile: &mut UserProfile, edit: ProfileEdit) {
    if let Some(username) = edit.username {
        profile.username = username;
    }
    profile.display_name = edit.display_name;
    profile.custom_status = edit.custom_status;
    if edit.presence != profile.presence {
        profile.presence_until = None;
    }
    profile.presence = edit.presence;
    if let Some(emoji) = edit.status_emoji {
        profile.status_emoji = emoji;
    }
}

pub fn pronouns(raw: Option<&str>) -> Act<Option<String>> {
    match raw.map(str::trim).filter(|p| !p.is_empty()) {
        None => Ok(None),
        Some(text) => clean_pronouns(text).map(Some).ok_or_else(|| format!("pronouns can be up to {MAX_PRONOUNS_CHARS} characters")),
    }
}

pub fn own_pronouns<'a>(servers: impl Iterator<Item = &'a commy_core::Server>, me: commy_core::UserId) -> Option<String> {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for pronouns in servers.filter_map(|server| server.pronouns.get(&me)) {
        match seen.iter_mut().find(|(text, _)| *text == pronouns.as_str()) {
            Some((_, count)) => *count += 1,
            None => seen.push((pronouns.as_str(), 1)),
        }
    }
    let most = seen.iter().map(|(_, count)| *count).max()?;
    seen.into_iter().find(|(_, count)| *count == most).map(|(text, _)| text.to_string())
}

pub fn future(at: Option<i64>, now: i64) -> Option<i64> {
    at.filter(|t| *t > now)
}

pub fn expired(presence_until: Option<i64>, status_until: Option<i64>, now: i64) -> (bool, bool) {
    (presence_until.is_some_and(|t| t <= now), status_until.is_some_and(|t| t <= now))
}

pub fn expire(profile: &mut UserProfile, presence: bool, status: bool) {
    if presence {
        profile.presence = Presence::Online;
        profile.presence_until = None;
    }
    if status {
        profile.custom_status = None;
        profile.status_emoji = None;
    }
}

pub fn emoji_avatar(raw: Option<String>) -> Act<Avatar> {
    let emoji = raw.unwrap_or_default().trim().to_string();
    if !is_emoji_like(&emoji) {
        return Err("pick a single emoji".into());
    }
    Ok(Avatar::Emoji(emoji))
}

pub const AVATAR_TOO_LARGE: &str = "avatar image is too large";
pub const AVATAR_NOT_IMAGE: &str = "avatar must be a JPEG, PNG or GIF image";

pub fn image_bytes(data: &str, max: usize, too_large: &str, not_image: &str) -> Act<Vec<u8>> {
    checked_bytes(data, max, too_large, not_image, is_jpeg_or_png)
}

pub fn server_picture_bytes(which: &str, data: &str) -> Act<Vec<u8>> {
    match which {
        "icon" => checked_bytes(data, MAX_SERVER_IMAGE_BYTES, SERVER_AVATAR_INVALID, SERVER_AVATAR_INVALID, is_server_picture),
        _ => image_bytes(data, MAX_SERVER_IMAGE_BYTES, SERVER_IMAGE_INVALID, SERVER_IMAGE_INVALID),
    }
}

pub fn avatar_bytes(data: &str, max: usize) -> Act<Vec<u8>> {
    checked_bytes(data, max, AVATAR_TOO_LARGE, AVATAR_NOT_IMAGE, is_profile_picture)
}

fn checked_bytes(data: &str, max: usize, too_large: &str, not_image: &str, valid: fn(&[u8]) -> bool) -> Act<Vec<u8>> {
    let bytes = data_encoding::BASE64.decode(data.as_bytes()).map_err(|_| "image data is not valid base64".to_string())?;
    if bytes.len() > max {
        return Err(too_large.into());
    }
    if !valid(&bytes) {
        return Err(not_image.into());
    }
    Ok(bytes)
}

pub fn shared_fields_match(a: &UserProfile, b: &UserProfile) -> bool {
    a.id == b.id
        && a.username == b.username
        && a.display_name == b.display_name
        && a.avatar == b.avatar
        && a.banner == b.banner
        && a.about == b.about
        && a.avatar_border == b.avatar_border
        && a.card_effect == b.card_effect
        && a.server_tag == b.server_tag
}

pub fn take_shared_fields(profile: &mut UserProfile, shared: &UserProfile) -> bool {
    if profile.id != shared.id || shared_fields_match(profile, shared) {
        return false;
    }
    profile.username = shared.username.clone();
    profile.display_name = shared.display_name.clone();
    profile.avatar = shared.avatar.clone();
    profile.banner = shared.banner.clone();
    profile.about = shared.about.clone();
    profile.avatar_border = shared.avatar_border.clone();
    profile.card_effect = shared.card_effect.clone();
    profile.server_tag = shared.server_tag.clone();
    true
}

pub fn for_list(profile: &UserProfile) -> UserProfile {
    let mut kept = profile.clone();
    kept.node = None;
    kept.activity = None;
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];

    #[test]
    fn a_profile_look_uses_built_in_borders_and_effects_only() {
        let chosen = look(Some("orbit"), Some(" aurora ")).unwrap();
        assert_eq!((chosen.avatar_border.as_deref(), chosen.card_effect.as_deref()), (Some("orbit"), Some("aurora")));
        let none = look(Some(""), None).unwrap();
        assert_eq!((none.avatar_border, none.card_effect), (None, None));
        assert_eq!(look(Some("gold"), None).err(), Some("unknown avatar border".into()));
        assert_eq!(look(None, Some("fire")).err(), Some("unknown profile effect".into()));
        let mut profile = UserProfile::new("a");
        apply_look(&mut profile, look(Some("ring"), Some("snow")).unwrap());
        assert_eq!(profile.avatar_border.as_deref(), Some("ring"));
        assert_eq!(profile.card_effect.as_deref(), Some("snow"));
    }

    #[test]
    fn presence_names_match_the_ui() {
        assert_eq!(presence("do_not_disturb"), Ok(Presence::DoNotDisturb));
        assert_eq!(presence("invisible"), Ok(Presence::Invisible));
        assert_eq!(presence("away"), Err("invalid presence".into()));
    }

    #[test]
    fn a_status_emoji_can_be_left_cleared_or_set() {
        assert_eq!(status_emoji(None), Ok(None));
        assert_eq!(status_emoji(Some("  ".into())), Ok(Some(None)));
        assert_eq!(status_emoji(Some("🎉".into())), Ok(Some(Some("🎉".into()))));
        assert!(status_emoji(Some("party".into())).is_err());
    }

    #[test]
    fn long_or_empty_names_and_statuses_are_dropped() {
        assert_eq!(display_name(Some("  Sam  ".into())), Some("Sam".into()));
        assert_eq!(display_name(Some("".into())), None);
        assert_eq!(display_name(Some("é".repeat(40))), None);
        assert_eq!(status_text(Some("x".repeat(MAX_STATUS_CHARS + 1))), None);
        assert_eq!(status_text(Some("out for lunch".into())), Some("out for lunch".into()));
    }

    #[test]
    fn about_me_has_a_limit() {
        assert_eq!(about("  hi  "), Ok("hi".into()));
        assert!(about(&"x".repeat(MAX_ABOUT_CHARS + 1)).is_err());
    }

    #[test]
    fn an_edit_keeps_the_status_emoji_unless_told() {
        let mut profile = UserProfile::new("sam");
        profile.status_emoji = Some("🌙".into());
        profile.presence_until = Some(5);
        let edit = ProfileEdit { username: None, display_name: Some("Sam".into()), custom_status: None, presence: Presence::Idle, status_emoji: None };
        apply_edit(&mut profile, edit);
        assert_eq!(profile.display_name.as_deref(), Some("Sam"));
        assert_eq!(profile.status_emoji.as_deref(), Some("🌙"));
        assert_eq!(profile.presence, Presence::Idle);
        assert_eq!(profile.presence_until, None);
        let edit = ProfileEdit { username: None, display_name: None, custom_status: None, presence: Presence::Idle, status_emoji: Some(None) };
        apply_edit(&mut profile, edit);
        assert_eq!(profile.status_emoji, None);
        assert_eq!(profile.username, "sam");
    }

    #[test]
    fn a_username_is_tidied_and_limited() {
        assert_eq!(username("  Commy   Staging\tQA "), Ok("Commy Staging QA".into()));
        assert_eq!(username("sa\u{7}m"), Ok("sam".into()));
        assert_eq!(username(&"x".repeat(MAX_USERNAME_BYTES)), Ok("x".repeat(MAX_USERNAME_BYTES)));
        assert_eq!(username(&"x".repeat(MAX_USERNAME_BYTES + 1)), Err(USERNAME_INVALID.into()));
        assert_eq!(username(&"é".repeat(MAX_USERNAME_BYTES / 2 + 1)), Err(USERNAME_INVALID.into()));
        assert_eq!(username("   "), Err(USERNAME_INVALID.into()));
        assert_eq!(username("\u{7}"), Err(USERNAME_INVALID.into()));
    }

    #[test]
    fn an_edit_changes_the_username_only_when_one_is_given() {
        assert_eq!(new_username(None), Ok(None));
        assert_eq!(new_username(Some(" newname ".into())), Ok(Some("newname".into())));
        assert!(new_username(Some(String::new())).is_err());
        let mut profile = UserProfile::new("old");
        let edit = ProfileEdit { username: Some("new".into()), display_name: None, custom_status: None, presence: Presence::Online, status_emoji: None };
        apply_edit(&mut profile, edit);
        assert_eq!(profile.username, "new");
    }

    #[test]
    fn a_new_username_reaches_your_other_devices() {
        let mut here = UserProfile::new("old");
        let mut elsewhere = here.clone();
        elsewhere.username = "new".into();
        assert!(!shared_fields_match(&here, &elsewhere));
        assert!(take_shared_fields(&mut here, &elsewhere));
        assert_eq!(here.username, "new");
    }

    #[test]
    fn own_pronouns_come_from_the_servers_that_most_agree() {
        let me = commy_core::UserId::new();
        let server_with = |pronouns: Option<&str>| {
            let mut server = commy_core::Server::new("s", commy_core::UserId::new());
            if let Some(text) = pronouns {
                server.pronouns.insert(me, text.into());
            }
            server.pronouns.insert(commy_core::UserId::new(), "he / him".into());
            server
        };
        let servers = [server_with(Some("she / her")), server_with(None), server_with(Some("they / them")), server_with(Some("she / her"))];
        assert_eq!(own_pronouns(servers.iter(), me).as_deref(), Some("she / her"));
        assert_eq!(own_pronouns(servers[1..2].iter(), me), None);
        assert_eq!(own_pronouns(std::iter::empty(), me), None);
    }

    #[test]
    fn pronouns_are_short_and_can_be_cleared() {
        assert_eq!(pronouns(Some("  they / them ")), Ok(Some("they / them".into())));
        assert_eq!(pronouns(Some("  ")), Ok(None));
        assert_eq!(pronouns(None), Ok(None));
        assert!(pronouns(Some(&"x".repeat(MAX_PRONOUNS_CHARS + 1))).is_err());
    }

    #[test]
    fn a_timed_presence_or_status_runs_out() {
        assert_eq!(future(Some(5), 10), None);
        assert_eq!(future(Some(15), 10), Some(15));
        assert_eq!(expired(Some(150), Some(200), 100), (false, false));
        assert_eq!(expired(Some(150), Some(200), 150), (true, false));
        assert_eq!(expired(Some(150), None, 200), (true, false));
        let mut profile = UserProfile::new("sam");
        profile.presence = Presence::DoNotDisturb;
        profile.presence_until = Some(150);
        profile.custom_status = Some("busy".into());
        profile.status_emoji = Some("🔕".into());
        expire(&mut profile, true, false);
        assert_eq!((profile.presence, profile.presence_until), (Presence::Online, None));
        assert_eq!(profile.custom_status.as_deref(), Some("busy"));
        expire(&mut profile, false, true);
        assert_eq!((profile.custom_status, profile.status_emoji), (None, None));
    }

    #[test]
    fn avatars_are_one_emoji_or_a_small_picture() {
        assert_eq!(emoji_avatar(Some("🐙".into())), Ok(Avatar::Emoji("🐙".into())));
        assert!(emoji_avatar(Some("ab".into())).is_err());
        let data = data_encoding::BASE64.encode(PNG);
        assert_eq!(image_bytes(&data, 100, "big", "bad"), Ok(PNG.to_vec()));
        assert_eq!(image_bytes(&data, 4, "big", "bad"), Err("big".into()));
        assert_eq!(image_bytes(&data_encoding::BASE64.encode(b"GIF89a"), 100, "big", "bad"), Err("bad".into()));
        assert_eq!(image_bytes("not base64!", 100, "big", "bad"), Err("image data is not valid base64".into()));
    }

    #[test]
    fn avatars_may_be_animated_gifs_but_banners_may_not() {
        let gif = data_encoding::BASE64.encode(b"GIF89a....");
        assert_eq!(avatar_bytes(&gif, 100), Ok(b"GIF89a....".to_vec()));
        assert_eq!(avatar_bytes(&gif, 4), Err(AVATAR_TOO_LARGE.into()));
        assert_eq!(avatar_bytes(&data_encoding::BASE64.encode(PNG), 100), Ok(PNG.to_vec()));
        assert_eq!(avatar_bytes(&data_encoding::BASE64.encode(b"RIFF\0\0\0\0WEBPVP8 "), 100), Err(AVATAR_NOT_IMAGE.into()));
        assert_eq!(image_bytes(&gif, 100, "big", "bad"), Err("bad".into()));
    }

    #[test]
    fn a_server_avatar_may_be_an_animated_gif_but_its_banner_may_not() {
        let gif = data_encoding::BASE64.encode(b"GIF89a....");
        assert_eq!(server_picture_bytes("icon", &gif), Ok(b"GIF89a....".to_vec()));
        assert_eq!(server_picture_bytes("icon", &data_encoding::BASE64.encode(PNG)), Ok(PNG.to_vec()));
        assert_eq!(server_picture_bytes("banner", &gif), Err(SERVER_IMAGE_INVALID.into()));
        assert_eq!(server_picture_bytes("invite", &gif), Err(SERVER_IMAGE_INVALID.into()));
        let webp = data_encoding::BASE64.encode(b"RIFF\0\0\0\0WEBPVP8 ");
        assert_eq!(server_picture_bytes("icon", &webp), Err(SERVER_AVATAR_INVALID.into()));
        let huge = data_encoding::BASE64.encode(&[b"GIF89a".as_slice(), &vec![0; MAX_SERVER_IMAGE_BYTES]].concat());
        assert_eq!(server_picture_bytes("icon", &huge), Err(SERVER_AVATAR_INVALID.into()));
    }

    #[test]
    fn another_device_shares_the_name_and_card_but_not_the_status() {
        let mut mine = UserProfile::new("sam");
        mine.custom_status = Some("here".into());
        let mut theirs = mine.clone();
        theirs.display_name = Some("Sammy".into());
        theirs.custom_status = None;
        assert!(take_shared_fields(&mut mine, &theirs));
        assert_eq!(mine.display_name.as_deref(), Some("Sammy"));
        assert_eq!(mine.custom_status.as_deref(), Some("here"));
        assert!(!take_shared_fields(&mut mine, &theirs));
        assert!(!take_shared_fields(&mut mine, &UserProfile::new("other")));
    }

    #[test]
    fn a_banner_set_on_another_device_reaches_this_one() {
        let mut mine = UserProfile::new("sam");
        let mut theirs = mine.clone();
        theirs.banner = Some("blob:".to_string() + &"ab".repeat(32));
        assert!(!shared_fields_match(&mine, &theirs));
        assert!(take_shared_fields(&mut mine, &theirs));
        assert_eq!(mine.banner, theirs.banner);
        theirs.banner = None;
        assert!(take_shared_fields(&mut mine, &theirs));
        assert_eq!(mine.banner, None);
    }

    #[test]
    fn a_server_tag_worn_on_another_device_is_worn_here_too() {
        let owner = commy_core::UserId::new();
        let mut server = commy_core::Server::new("Rocket Club", owner);
        server.tag = commy_core::server_tag::ServerTag::new("rkt", None, "blue", "none");
        let mut mine = UserProfile::new("sam");
        let mut theirs = mine.clone();
        theirs.server_tag = commy_core::server_tag::WornTag::of(&server);
        assert!(!shared_fields_match(&mine, &theirs));
        assert!(take_shared_fields(&mut mine, &theirs));
        assert_eq!(mine.server_tag, theirs.server_tag);
        theirs.server_tag = None;
        assert!(take_shared_fields(&mut mine, &theirs));
        assert_eq!(mine.server_tag, None);
    }

    #[test]
    fn about_me_border_and_effect_follow_the_other_device() {
        let mut mine = UserProfile::new("sam");
        let mut theirs = mine.clone();
        theirs.about = Some("hello".into());
        theirs.avatar_border = Some("orbit".into());
        theirs.card_effect = Some("snow".into());
        assert!(take_shared_fields(&mut mine, &theirs));
        assert_eq!(mine.about.as_deref(), Some("hello"));
        assert_eq!(mine.avatar_border.as_deref(), Some("orbit"));
        assert_eq!(mine.card_effect.as_deref(), Some("snow"));
        assert!(shared_fields_match(&mine, &theirs));
    }

    const SHARED_WITH_YOUR_DEVICES: &[&str] = &["username", "display_name", "avatar", "banner", "about", "avatar_border", "card_effect", "server_tag"];
    const KEPT_PER_DEVICE: &[&str] = &[
        "id",
        "presence",
        "custom_status",
        "node",
        "status_emoji",
        "activity",
        "activity_cover",
        "activity_since",
        "identity",
        "presence_until",
        "phone_until",
        "home",
    ];

    fn every_field_set() -> UserProfile {
        let person = commy_core::Identity::generate();
        let server = commy_core::Identity::generate();
        let mut theirs = UserProfile::new("sam_elsewhere");
        theirs.display_name = Some("Sammy".into());
        theirs.avatar = Some("\u{1f980}".into());
        theirs.presence = Presence::Idle;
        theirs.custom_status = Some("on the train".into());
        theirs.node = Some("other-device-node".into());
        theirs.status_emoji = Some("\u{1f682}".into());
        theirs.activity = Some("Playing chess".into());
        theirs.activity_cover = Some("co1".into());
        theirs.activity_since = Some(1_700_000_000);
        theirs.about = Some("hello from the phone".into());
        theirs.identity = Some(person.public());
        theirs.presence_until = Some(1_800_000_000_000);
        theirs.banner = Some("blob:".to_string() + &"cd".repeat(32));
        theirs.server_tag = Some(commy_core::server_tag::WornTag {
            server: commy_core::ServerId::new(),
            name: "Rust Hangout".into(),
            tag: commy_core::server_tag::ServerTag { letters: "RUST".into(), emoji: None, color: "orange".into(), effect: "shine".into() },
        });
        theirs.avatar_border = Some("orbit".into());
        theirs.card_effect = Some("snow".into());
        theirs.phone_until = Some(1_800_000_000_000);
        theirs.home = Some(commy_core::home::HomeCard {
            home: "https://example.org".into(),
            user: theirs.id,
            identity: person.public(),
            key: server.public(),
            issued: 1,
            expires: 2,
            sig: commy_core::server_key::sign(&server, "test", "https://example.org", b"card"),
        });
        theirs
    }

    fn fields_of(profile: &UserProfile) -> serde_json::Map<String, serde_json::Value> {
        match serde_json::to_value(profile).expect("a profile turns into JSON") {
            serde_json::Value::Object(fields) => fields,
            other => panic!("a profile is a JSON object, got {other}"),
        }
    }

    #[test]
    fn every_profile_field_is_either_shared_with_your_devices_or_kept_per_device() {
        let named: Vec<&str> = SHARED_WITH_YOUR_DEVICES.iter().chain(KEPT_PER_DEVICE).copied().collect();
        let unnamed: Vec<String> = fields_of(&UserProfile::new("sam")).keys().filter(|field| !named.contains(&field.as_str())).cloned().collect();
        assert!(unnamed.is_empty(), "decide whether these profile fields follow you to your other devices, then add them to SHARED_WITH_YOUR_DEVICES or KEPT_PER_DEVICE: {unnamed:?}");
    }

    #[test]
    fn each_shared_field_set_on_another_device_reaches_this_one_and_nothing_else_does() {
        let mine = UserProfile::new("sam");
        let mut elsewhere = every_field_set();
        elsewhere.id = mine.id;
        if let Some(card) = elsewhere.home.as_mut() {
            card.user = mine.id;
        }
        let mine_fields = fields_of(&mine);
        let elsewhere_fields = fields_of(&elsewhere);
        for (field, value) in &elsewhere_fields {
            if field == "id" {
                continue;
            }
            assert_ne!(Some(value), mine_fields.get(field), "every_field_set must give {field} a value this device does not have");
        }
        let mut taken = mine.clone();
        assert!(take_shared_fields(&mut taken, &elsewhere));
        let taken_fields = fields_of(&taken);
        for field in SHARED_WITH_YOUR_DEVICES {
            assert_eq!(taken_fields.get(*field), elsewhere_fields.get(*field), "{field} set on another device never reaches this one");
        }
        for field in KEPT_PER_DEVICE {
            assert_eq!(taken_fields.get(*field), mine_fields.get(*field), "{field} is kept per device, but another device overwrote it");
        }
        assert!(shared_fields_match(&taken, &elsewhere));
    }
}

