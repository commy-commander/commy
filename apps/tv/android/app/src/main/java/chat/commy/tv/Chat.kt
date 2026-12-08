package chat.commy.tv

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

object SentAt {
    private val format = DateTimeFormatter.ofPattern("MMM d, h:mm a")

    fun words(at: Instant, zone: ZoneId = ZoneId.systemDefault()): String = format.withZone(zone).format(at)
}

@Composable
fun RichText(content: String, size: Int = 34, color: Color = Tone.text, lines: Int = Int.MAX_VALUE) {
    val expressions = LocalModel.current.expressions
    val pieces = ExpressionText.pieces(content)
    val side = if (ExpressionText.onlyEmoji(pieces)) size * 2.4f else size * 1.25f
    LaunchedEffect(content) {
        for (piece in pieces) if (piece is ExpressionText.Piece.Emoji) expressions.want(piece.ref)
    }
    val inline = mutableMapOf<String, InlineTextContent>()
    val text = buildAnnotatedString {
        for (piece in pieces) {
            when (piece) {
                is ExpressionText.Piece.Words -> append(piece.text)
                is ExpressionText.Piece.Emoji -> {
                    val picture = expressions.pictures[piece.ref]
                    if (picture != null) {
                        inline[piece.ref] = InlineTextContent(Placeholder(side.sp, side.sp, PlaceholderVerticalAlign.TextCenter)) {
                            PictureView(picture, Modifier.fillMaxSize())
                        }
                        appendInlineContent(piece.ref, ":${piece.name}:")
                    } else {
                        withStyle(SpanStyle(color = Tone.muted)) { append(":${piece.name}:") }
                    }
                }
            }
        }
    }
    BasicText(text, style = Type.style(size, color = color), inlineContent = inline, maxLines = lines)
}

@Composable
fun NameText(name: String, emojis: List<EmojiInfo>, size: Int = 32, side: Int = 40, weight: FontWeight = FontWeight.Normal, color: Color = Tone.text) {
    val expressions = LocalModel.current.expressions
    val lead = NameLead.of(name, emojis)
    LaunchedEffect(lead?.ref) { lead?.let { expressions.want(it.ref) } }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy((side / 4).dp)) {
        val picture = lead?.let { expressions.pictures[it.ref] }
        if (picture != null) PictureView(picture, Modifier.size(side.dp))
        Words(lead?.rest ?: name, size, weight = weight, color = color, lines = 1)
    }
}

object NameLead {
    data class Parts(val ref: String, val rest: String)

    fun of(name: String, emojis: List<EmojiInfo>): Parts? {
        if (emojis.isEmpty()) return null
        val match = ExpressionText.nameLead.find(name) ?: return null
        val emoji = emojis.firstOrNull { it.name == match.groupValues[1] } ?: return null
        return Parts(emoji.image, name.substring(match.range.last + 1))
    }
}

@Composable
fun StickerView(sticker: ExpressionText.Token) {
    val expressions = LocalModel.current.expressions
    LaunchedEffect(sticker.ref) { expressions.want(sticker.ref) }
    Box(Modifier.size(260.dp), contentAlignment = Alignment.CenterStart) {
        val picture = expressions.pictures[sticker.ref]
        if (picture != null) {
            PictureView(picture, Modifier.fillMaxSize())
        } else {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Glyph("smile", 30, Tone.muted)
                Words("Sticker: ${sticker.name.replace('_', ' ')}", 30, color = Tone.muted)
            }
        }
    }
}

@Composable
fun LinkedPicture(url: String) {
    val linked = LocalModel.current.linked
    LaunchedEffect(url) { linked.want(url) }
    val picture = linked.pictures[url]
    if (picture != null) {
        PictureView(picture, Modifier.widthIn(max = 640.dp).heightIn(max = 360.dp).clip(RoundedCornerShape(18.dp)))
    } else {
        Box(Modifier.size(width = 420.dp, height = 236.dp).background(Tone.section, RoundedCornerShape(18.dp)), contentAlignment = Alignment.Center) {
            Glyph("picture", 56, Tone.dim)
        }
    }
}

@Composable
fun ReactionRow(reactions: List<Reaction>, me: String?) {
    val expressions = LocalModel.current.expressions
    Row(Modifier.padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        for (reaction in reactions.take(8)) {
            val token = ExpressionText.emoji(reaction.emoji)
            LaunchedEffect(reaction.emoji) { token?.let { expressions.want(it.ref) } }
            val mine = me != null && reaction.users.contains(me)
            Row(
                Modifier.height(52.dp).background(if (mine) Tone.active else Tone.section, CircleShape).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                val picture = token?.let { expressions.pictures[it.ref] }
                when {
                    picture != null -> PictureView(picture, Modifier.size(38.dp))
                    token != null -> Words(":${token.name}:", 24, color = Tone.muted)
                    else -> Words(reaction.emoji, 30)
                }
                Words("${reaction.count}", 26, weight = FontWeight.SemiBold, color = Tone.header)
            }
        }
    }
}

@Composable
fun MessageFace(message: MessageInfo, me: String?, sealedWords: String = "This message can't be opened on this Google TV.") {
    val blocked = LocalModel.current.blocked.contains(message.authorId)
    if (blocked) {
        Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            Box(Modifier.size(68.dp), contentAlignment = Alignment.Center) { Glyph("hand", 30, Tone.muted) }
            Words("Message from someone you blocked", 28, color = Tone.muted)
        }
        return
    }
    Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
        Face(message.authorId, message.authorName, 68)
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Words(message.authorName, 28, weight = FontWeight.SemiBold, color = Tone.header, lines = 1)
                message.sentAt?.let { Words(SentAt.words(it), 24, color = Tone.muted, lines = 1) }
                if (message.edited) Words("edited", 24, color = Tone.muted)
            }
            when (val body = message.body) {
                is MessageInfo.Body.Words -> RichText(body.text)
                is MessageInfo.Body.Sealed -> Words(sealedWords, 30, color = Tone.muted)
                is MessageInfo.Body.Sticker -> StickerView(body.token)
                is MessageInfo.Body.Picture -> LinkedPicture(body.url)
            }
            if (message.reactions.isNotEmpty()) ReactionRow(message.reactions, me)
        }
    }
}

@Composable
fun MessageRow(message: MessageInfo, me: String?, target: ReportTarget?) {
    val model = LocalModel.current
    val askable = target != null && message.authorId != me
    Pressable(
        onClick = { if (askable && target != null) model.askAbout(target) },
        onLongClick = if (askable && target != null) ({ model.askAbout(target) }) else null,
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(22.dp),
        lit = Tone.raised,
        scale = 1f,
    ) { MessageFace(message, me) }
}
