package chat.commy.tv

import java.net.URI
import java.time.Instant
import java.time.OffsetDateTime

private fun Json.strings(key: String): List<String> = this[key]?.items?.mapNotNull { it.text } ?: emptyList()

data class ServerRow(val id: String, val name: String, val memberCount: Int, val icon: String?) {
    companion object {
        fun from(json: Json): ServerRow? {
            val id = json["id"]?.text ?: return null
            return ServerRow(id, json["name"]?.text ?: "", json["member_count"]?.number?.toInt() ?: 0, json["icon"]?.text)
        }

        fun list(reply: String): List<ServerRow> = Json.parse(reply)?.items?.mapNotNull(::from) ?: emptyList()
    }
}

data class ChannelInfo(
    val id: String,
    val name: String,
    val kind: String,
    val topic: String? = null,
    val voiceUsers: List<String> = emptyList(),
    val voiceUserIds: List<String> = emptyList(),
    val voiceMuted: List<Boolean> = emptyList(),
    val parent: String? = null,
    val position: Long = 0,
    val canView: Boolean = true,
    val canSend: Boolean = true,
    val activity: Json? = null,
    val activityChannel: Json? = null,
    val mediaWatch: Json? = null,
) {
    val holdsMessages: Boolean get() = kind == "text" || kind == "announcement"
    val isVoice: Boolean get() = kind == "voice" || kind == "stage"

    companion object {
        fun from(json: Json): ChannelInfo? {
            val id = json["id"]?.text ?: return null
            return ChannelInfo(
                id = id,
                name = json["name"]?.text ?: "",
                kind = json["kind"]?.text ?: "text",
                topic = json["topic"]?.text,
                voiceUsers = json.strings("voice_users"),
                voiceUserIds = json.strings("voice_user_ids"),
                voiceMuted = json["voice_muted"]?.items?.map { it.flag ?: false } ?: emptyList(),
                parent = json["parent"]?.text,
                position = json["position"]?.number?.toLong() ?: 0,
                canView = json["can_view"]?.flag ?: true,
                canSend = json["can_send"]?.flag ?: true,
                activity = json["activity"],
                activityChannel = json["activity_channel"],
                mediaWatch = json["media_watch"],
            )
        }
    }
}

data class EmojiInfo(val name: String, val image: String)

data class ScreenShareInfo(val user: String, val name: String, val channel: String)

data class MemberInfo(
    val id: String,
    val name: String,
    val presence: String = "offline",
    val avatar: String? = null,
    val avatarProvider: String? = null,
    val customStatus: String? = null,
    val bot: Boolean = false,
    val voiceChannel: String? = null,
    val voiceScreen: Boolean = false,
) {
    val online: Boolean get() = presence == "online" || presence == "idle" || presence == "do_not_disturb"

    companion object {
        fun from(json: Json): MemberInfo? {
            val id = json["id"]?.text ?: return null
            return MemberInfo(
                id = id,
                name = json["name"]?.text ?: "",
                presence = json["presence"]?.text ?: "offline",
                avatar = json["avatar"]?.text,
                avatarProvider = json["avatar_provider"]?.text,
                customStatus = json["custom_status"]?.text,
                bot = json["bot"]?.flag ?: false,
                voiceChannel = json["voice_channel"]?.text,
                voiceScreen = json["voice_screen"]?.flag ?: false,
            )
        }
    }
}

enum class Feed(val event: String, val watchCommand: String, val stopCommand: String) {
    Screen("video-frame", "watch_screen", "stop_watching"),
    Camera("camera-frame", "watch_camera", "stop_watching_camera");

    companion object {
        fun of(event: String): Feed? = entries.firstOrNull { it.event == event }
    }
}

data class Watch(val feed: Feed, val user: String, val name: String) {
    val id: String get() = "${feed.name.lowercase()}:$user"
}

data class LiveItem(val server: ServerRow, val channel: ChannelInfo, val kind: Kind) {
    sealed class Kind {
        data class Watching(val title: String, val listen: Boolean) : Kind()
        data class Screen(val name: String) : Kind()
        data object Voice : Kind()
    }

    val id: String get() = channel.id

    val rank: Int
        get() = when (kind) {
            is Kind.Watching -> 0
            is Kind.Screen -> 1
            Kind.Voice -> 2
        }
}

data class ChannelGroup(val id: String, val name: String, val channels: List<ChannelInfo>)

data class ServerInfo(
    val id: String,
    val name: String,
    val icon: String?,
    val emojis: List<EmojiInfo>,
    val channels: List<ChannelInfo>,
    val members: List<MemberInfo>,
    val screenShares: List<ScreenShareInfo>,
    val cameras: List<String>,
    val afkChannel: String? = null,
) {
    val online: Int get() = members.count { it.online }

    fun isAfk(channel: ChannelInfo): Boolean = channel.id == afkChannel

    fun nameOf(user: String): String? = members.firstOrNull { it.id == user }?.name

    fun live(row: ServerRow): List<LiveItem> =
        channels.filter { it.isVoice && it.canView && it.voiceUsers.isNotEmpty() && !isAfk(it) }.map { channel ->
            val run = WatchRun.of(channel.activity, channel.mediaWatch)
            val share = screenShares.firstOrNull { it.channel == channel.id }
            when {
                run != null -> LiveItem(row, channel, LiveItem.Kind.Watching(run.title, run.listen))
                share != null -> LiveItem(row, channel, LiveItem.Kind.Screen(share.name))
                else -> LiveItem(row, channel, LiveItem.Kind.Voice)
            }
        }

    fun screens(channel: ChannelInfo): List<Watch> =
        screenShares.filter { it.channel == channel.id }.map { Watch(Feed.Screen, it.user, it.name) }

    fun cameras(channel: ChannelInfo): List<Watch> =
        channel.voiceUserIds.zip(channel.voiceUsers).filter { cameras.contains(it.first) }.map { Watch(Feed.Camera, it.first, it.second) }

    val groups: List<ChannelGroup>
        get() {
            val shown = channels.filter { it.canView && (it.holdsMessages || it.isVoice) && !isAfk(it) }
            val categories = channels.filter { it.kind == "category" }.sortedBy { it.position }
            val loose = shown.filter { it.parent == null }.sortedBy { it.position }
            val groups = mutableListOf<ChannelGroup>()
            if (loose.isNotEmpty()) groups += ChannelGroup("", "", loose)
            for (category in categories) {
                val inside = shown.filter { it.parent == category.id }.sortedBy { it.position }
                if (inside.isNotEmpty()) groups += ChannelGroup(category.id, category.name, inside)
            }
            return groups
        }

    companion object {
        fun from(json: Json): ServerInfo? {
            val id = json["id"]?.text ?: return null
            return ServerInfo(
                id = id,
                name = json["name"]?.text ?: "",
                icon = json["icon"]?.text,
                emojis = json["emojis"]?.items?.mapNotNull { e -> e["name"]?.text?.let { n -> e["image"]?.text?.let { EmojiInfo(n, it) } } } ?: emptyList(),
                channels = json["channels"]?.items?.mapNotNull(ChannelInfo::from) ?: emptyList(),
                members = json["members"]?.items?.mapNotNull(MemberInfo::from) ?: emptyList(),
                screenShares = json["screen_shares"]?.items?.mapNotNull { s ->
                    val user = s["user"]?.text ?: return@mapNotNull null
                    ScreenShareInfo(user, s["name"]?.text ?: "", s["channel"]?.text ?: "")
                } ?: emptyList(),
                cameras = json.strings("cameras"),
                afkChannel = json["afk_channel"]?.text,
            )
        }

        fun parse(reply: String): ServerInfo? = Json.parse(reply)?.let(::from)
    }
}

data class Reaction(val emoji: String, val count: Int, val users: List<String>) {
    companion object {
        fun list(json: Json?): List<Reaction> = json?.items?.mapNotNull { r ->
            r["emoji"]?.text?.let { Reaction(it, r["count"]?.number?.toInt() ?: 0, r.strings("users")) }
        } ?: emptyList()
    }
}

data class MessageInfo(
    val id: String,
    val authorId: String,
    val authorName: String,
    val content: String,
    val createdAt: String,
    val edited: Boolean = false,
    val sealed: Boolean = false,
    val reactions: List<Reaction> = emptyList(),
) {
    sealed class Body {
        data class Words(val text: String) : Body()
        data class Sticker(val token: ExpressionText.Token) : Body()
        data class Picture(val url: String) : Body()
        data object Sealed : Body()
    }

    val body: Body
        get() {
            if (sealed) return Body.Sealed
            val trimmed = content.trim()
            ExpressionText.sticker(trimmed)?.let { return Body.Sticker(it) }
            if (trimmed.isNotEmpty() && trimmed.none { it.isWhitespace() }) {
                val url = runCatching { URI(trimmed) }.getOrNull()
                val host = url?.host?.lowercase()
                if (url != null && url.scheme == "https" && host != null) {
                    val ending = url.path.orEmpty().substringAfterLast('/').substringAfterLast('.', "").lowercase()
                    val picture = ending in setOf("gif", "webp", "png", "jpg", "jpeg")
                    if (picture || host == "klipy.com" || host.endsWith(".klipy.com")) return Body.Picture(trimmed)
                }
            }
            return Body.Words(content)
        }

    val sentAt: Instant?
        get() = runCatching { OffsetDateTime.parse(createdAt).toInstant() }.getOrNull()
            ?: runCatching { Instant.parse(createdAt) }.getOrNull()

    companion object {
        fun from(json: Json): MessageInfo? {
            val id = json["id"]?.text ?: return null
            return MessageInfo(
                id = id,
                authorId = json["author_id"]?.text ?: "",
                authorName = json["author_name"]?.text ?: "",
                content = json["content"]?.text ?: "",
                createdAt = json["created_at"]?.text ?: "",
                edited = json["edited"]?.flag ?: false,
                sealed = json["sealed"]?.flag ?: false,
                reactions = Reaction.list(json["reactions"]),
            )
        }

        fun list(reply: String): List<MessageInfo> = Json.parse(reply)?.items?.mapNotNull(::from) ?: emptyList()
    }
}

data class DmThread(
    val user: String,
    val name: String,
    val lastMessage: String,
    val lastAt: String,
    val kind: String,
    val blocked: Boolean = false,
) {
    val id: String get() = user

    companion object {
        fun from(json: Json): DmThread? {
            val user = json["user"]?.text ?: return null
            return DmThread(
                user = user,
                name = json["name"]?.text ?: "",
                lastMessage = json["last_message"]?.text ?: "",
                lastAt = json["last_at"]?.text ?: "",
                kind = json["kind"]?.text ?: "inbox",
                blocked = json["blocked"]?.flag ?: false,
            )
        }

        fun list(reply: String): List<DmThread> = Json.parse(reply)?.items?.mapNotNull(::from) ?: emptyList()
    }
}

object DmMessages {
    fun shown(reply: String, myName: String?): List<MessageInfo> =
        Json.parse(reply)?.items?.mapNotNull { m ->
            val id = m["id"]?.text ?: return@mapNotNull null
            val outgoing = m["outgoing"]?.flag ?: false
            val fromName = m["from_name"]?.text ?: ""
            MessageInfo(
                id = id,
                authorId = m["from"]?.text ?: "",
                authorName = if (outgoing) myName ?: fromName else fromName,
                content = m["content"]?.text ?: "",
                createdAt = m["created_at"]?.text ?: "",
                edited = m["edited"]?.flag ?: false,
                sealed = false,
                reactions = Reaction.list(m["reactions"]),
            )
        } ?: emptyList()
}

object ExpressionText {
    private const val REFERENCE = "[A-Za-z0-9]{1,128}@[A-Za-z0-9]{1,128}"
    private val emojiToken = Regex("<:([a-z0-9_]{2,32}):($REFERENCE)>")
    private val stickerToken = Regex("^<sticker:([a-z0-9_]{2,32}):($REFERENCE)>$")
    val nameLead = Regex("^:([a-z0-9_]{2,32}):[-_ ]?")

    sealed class Piece {
        data class Words(val text: String) : Piece()
        data class Emoji(val name: String, val ref: String) : Piece()
    }

    data class Token(val name: String, val ref: String)

    fun sticker(content: String): Token? = stickerToken.find(content.trim())?.let { Token(it.groupValues[1], it.groupValues[2]) }

    fun emoji(content: String): Token? {
        val trimmed = content.trim()
        val found = emojiToken.find(trimmed) ?: return null
        val token = Token(found.groupValues[1], found.groupValues[2])
        return if ("<:${token.name}:${token.ref}>" == trimmed) token else null
    }

    fun pieces(content: String): List<Piece> {
        val pieces = mutableListOf<Piece>()
        var from = 0
        for (match in emojiToken.findAll(content)) {
            if (from < match.range.first) pieces += Piece.Words(content.substring(from, match.range.first))
            pieces += Piece.Emoji(match.groupValues[1], match.groupValues[2])
            from = match.range.last + 1
        }
        if (from < content.length) pieces += Piece.Words(content.substring(from))
        return pieces
    }

    fun onlyEmoji(pieces: List<Piece>): Boolean {
        var emoji = 0
        for (piece in pieces) {
            when (piece) {
                is Piece.Emoji -> emoji += 1
                is Piece.Words -> if (piece.text.isNotBlank()) return false
            }
        }
        return emoji in 1..6
    }
}
