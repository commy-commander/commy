package chat.commy.tv

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.scale
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.animation.core.animateFloat
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Border
import androidx.tv.material3.ClickableSurfaceDefaults
import androidx.tv.material3.Surface
import androidx.tv.material3.Text
import androidx.compose.ui.graphics.ImageBitmap
import android.graphics.drawable.Drawable
import android.widget.ImageView
import androidx.compose.ui.viewinterop.AndroidView

object Tone {
    val night = Color(0xFF121526)
    val sky = Color(0xFF0B0E24)
    val pane = Color(0xFF161A2E)
    val section = Color(0xFF1A2042)
    val raised = Color(0xFF252C55)
    val active = Color(0xFF3D4886)
    val header = Color(0xFFF1F2FF)
    val focusRing = Color(0xFFF1F2FF)
    val text = Color(0xFFD6D9F0)
    val muted = Color(0xFFA5ABCC)
    val dim = Color(0xFF5A6185)
    val accent = Color(0xFF6273F8)
    val accentLit = Color(0xFF8F9CFF)
    val accentStrong = Color(0xFF5262EC)
    val orchid = Color(0xFFB48CFF)
    val live = Color(0xFF62D6A0)
    val danger = Color(0xFFFFB3B3)
    val mainKey = Brush.verticalGradient(listOf(Color(0xFF5565EF), Color(0xFF4A59D6)))
    val record = Brush.linearGradient(listOf(orchid, accent, Color(0xFF5EC8F2)))
    val faces = listOf(
        Color(0xFF5EC8F2) to Color(0xFF0D2A3A),
        Color(0xFF5262EC) to Color.White,
        Color(0xFFFF8F7A) to Color(0xFF40160E),
        Color(0xFFB48CFF) to Color(0xFF1B1440),
        Color(0xFF62D6A0) to Color(0xFF0E3323),
    )

    fun faceLook(id: String): Pair<Color, Color> {
        var hash = 0u
        for (point in id.codePoints()) hash = hash * 31u + point.toUInt()
        return faces[(hash % faces.size.toUInt()).toInt()]
    }
}

object Type {
    val onest = FontFamily(
        Font(R.font.onest_regular, FontWeight.Normal),
        Font(R.font.onest_regular, FontWeight.Medium),
        Font(R.font.onest_semibold, FontWeight.SemiBold),
        Font(R.font.onest_bold, FontWeight.Bold),
    )
    val display = FontFamily(
        Font(R.font.funneldisplay_bold, FontWeight.Bold),
        Font(R.font.funneldisplay_extrabold, FontWeight.ExtraBold),
    )

    fun style(size: Int, weight: FontWeight = FontWeight.Normal, color: Color = Tone.text, family: FontFamily = onest): TextStyle =
        TextStyle(fontFamily = family, fontSize = size.sp, fontWeight = weight, color = color)
}

val LocalModel = staticCompositionLocalOf<TvModel> { error("no model") }

@Composable
fun TvScale(content: @Composable () -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val outer = LocalDensity.current
        val widthPx = with(outer) { maxWidth.toPx() }
        val scaled = Density(density = widthPx / 1920f, fontScale = 1f)
        CompositionLocalProvider(LocalDensity provides scaled) { content() }
    }
}

@Composable
fun Words(
    text: String,
    size: Int,
    modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Normal,
    color: Color = Tone.text,
    lines: Int = Int.MAX_VALUE,
    family: FontFamily = Type.onest,
    align: androidx.compose.ui.text.style.TextAlign? = null,
) {
    Text(
        text,
        modifier = modifier,
        style = Type.style(size, weight, color, family),
        maxLines = lines,
        overflow = TextOverflow.Ellipsis,
        textAlign = align,
    )
}

object Glyphs {
    private val paths = mapOf(
        "hash" to "M5 9h14M5 15h14M10 4L8 20M16 4l-2 16",
        "speaker" to "M4 10v4h4l5 4V6L8 10H4z M16.5 9a4 4 0 0 1 0 6",
        "play" to "M8 5v14l11-7z",
        "leave" to "M14 4h5v16h-5 M10 8l-4 4 4 4M6 12h10",
        "film" to "M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z M7 5v14M17 5v14M3 9h4M3 15h4M17 9h4M17 15h4",
        "phone" to "M9 3h6a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M11 18h2",
        "tv" to "M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z M8 21h8",
        "pause" to "M9 5v14M15 5v14",
        "list" to "M9 6h11M9 12h11M9 18h11M4 6h.01M4 12h.01M4 18h.01",
        "check" to "M5 12l5 5 9-10",
        "dots" to "M6 12h.01M12 12h.01M18 12h.01",
        "grid" to "M5.5 4h3A1.5 1.5 0 0 1 10 5.5v3A1.5 1.5 0 0 1 8.5 10h-3A1.5 1.5 0 0 1 4 8.5v-3A1.5 1.5 0 0 1 5.5 4z M15.5 4h3A1.5 1.5 0 0 1 20 5.5v3a1.5 1.5 0 0 1-1.5 1.5h-3A1.5 1.5 0 0 1 14 8.5v-3A1.5 1.5 0 0 1 15.5 4z M5.5 14h3a1.5 1.5 0 0 1 1.5 1.5v3A1.5 1.5 0 0 1 8.5 20h-3A1.5 1.5 0 0 1 4 18.5v-3A1.5 1.5 0 0 1 5.5 14z M15.5 14h3a1.5 1.5 0 0 1 1.5 1.5v3a1.5 1.5 0 0 1-1.5 1.5h-3a1.5 1.5 0 0 1-1.5-1.5v-3a1.5 1.5 0 0 1 1.5-1.5z",
        "stack" to "M7 9h10a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2z M7 6h10M9 3h6",
        "filter" to "M4 7h16M7 12h10M10 17h4",
        "sort" to "M8 4v16M4 8l4-4 4 4M16 20V4M12 16l4 4 4-4",
        "search" to "M11 5a6 6 0 1 1 0 12a6 6 0 1 1 0-12z M20 20l-4.5-4.5",
        "mic" to "M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3z M5 11a7 7 0 0 0 14 0M12 18v3",
        "micOff" to "M15 9.3V6a3 3 0 0 0-5.7-1.3 M9 9v2a3 3 0 0 0 5 2.2 M5 11a7 7 0 0 0 11.5 5.4 M19 11a7 7 0 0 1-.6 2.8 M12 18v3 M4 4l16 16",
        "back" to "M15 5l-7 7 7 7",
        "next" to "M9 5l7 7-7 7",
        "plus" to "M12 5v14M5 12h14",
        "close" to "M6 6l12 12M18 6L6 18",
        "headphones" to "M4 15v-3a8 8 0 0 1 16 0v3 M4 15a2 2 0 0 1 2-2h1v7H6a2 2 0 0 1-2-2z M20 15a2 2 0 0 0-2-2h-1v7h1a2 2 0 0 0 2-2z",
        "people" to "M9 11a3.5 3.5 0 1 0 0-7a3.5 3.5 0 1 0 0 7z M3 20a6 6 0 0 1 12 0 M16 4.5a3.5 3.5 0 0 1 0 6.5 M18 14a6 6 0 0 1 3 6",
        "screen" to "M4 5h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z M9 20h6 M12 17v3",
        "video" to "M4 7h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1z M16 10l5-3v10l-5-3",
        "hand" to "M8 13V5.5a1.5 1.5 0 0 1 3 0V11 M11 10.5v-7a1.5 1.5 0 0 1 3 0V11 M14 5.5a1.5 1.5 0 0 1 3 0V12 M17 8.5a1.5 1.5 0 0 1 3 0V15a6 6 0 0 1-6 6h-1.5a6 6 0 0 1-4.8-2.4L4.6 15a1.6 1.6 0 0 1 2.4-2l1 1",
        "qr" to "M4 4h6v6H4z M14 4h6v6h-6z M4 14h6v6H4z M14 14h2v2h-2z M18 18h2v2h-2z M14 18h2 M18 14h2",
        "music" to "M9 18V6l11-2v12 M6 21a3 3 0 1 0 0-6a3 3 0 1 0 0 6z M17 19a3 3 0 1 0 0-6a3 3 0 1 0 0 6z",
        "smile" to "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0-18z M8.5 14a4 4 0 0 0 7 0 M9 9.5h.01M15 9.5h.01",
        "picture" to "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z M4 16l5-5 4 4 3-3 4 4 M15.5 8.5h.01",
        "watched" to "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0-18z M8 12l3 3 5-6",
    )
    private val filled = setOf("play")
    private val cache = mutableMapOf<String, ImageVector>()

    fun vector(name: String): ImageVector = cache.getOrPut(name) {
        val nodes = PathParser().parsePathString(paths[name] ?: paths.getValue("dots")).toNodes()
        val heavy = name == "dots" || name == "pause"
        ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).apply {
            addPath(
                pathData = nodes,
                fill = if (name in filled) SolidColor(Color.White) else null,
                stroke = SolidColor(Color.White),
                strokeLineWidth = if (heavy) 3f else 2f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }.build()
    }
}

@Composable
fun Glyph(name: String, size: Int, color: Color, modifier: Modifier = Modifier) {
    Image(
        rememberVectorPainter(Glyphs.vector(name)),
        contentDescription = null,
        modifier = modifier.size(size.dp),
        colorFilter = androidx.compose.ui.graphics.ColorFilter.tint(color),
    )
}

fun Modifier.bleed(edge: Dp): Modifier = layout { measurable, constraints ->
    val side = edge.roundToPx()
    val placeable = measurable.measure(constraints.offset(horizontal = side * 2))
    layout(placeable.width - side * 2, placeable.height) { placeable.place(-side, 0) }
}

@Composable
fun HomeSky(modifier: Modifier = Modifier) {
    val starsA = ImageBitmap.imageResource(R.drawable.stars_a)
    val starsB = ImageBitmap.imageResource(R.drawable.stars_b)
    val tileA = remember(starsA) { ShaderBrush(ImageShader(starsA, TileMode.Repeated, TileMode.Repeated)) }
    val tileB = remember(starsB) { ShaderBrush(ImageShader(starsB, TileMode.Repeated, TileMode.Repeated)) }
    Box(
        modifier.fillMaxSize().drawBehind {
            drawRect(Tone.sky)
            drawRect(tileA)
            scale(-1f, 1f, center) { drawRect(tileB) }
            drawRect(
                Brush.radialGradient(
                    listOf(Color(0xFF7686FF).copy(alpha = 0.22f), Color(0xFF5466F0).copy(alpha = 0.08f), Color.Transparent),
                    center = Offset(size.width * 0.88f, -size.height * 0.14f),
                    radius = 1400f,
                ),
            )
            drawRect(
                Brush.radialGradient(
                    listOf(Tone.accent.copy(alpha = 0.18f), Tone.accent.copy(alpha = 0.05f), Color.Transparent),
                    center = Offset(-size.width * 0.12f, size.height * 1.12f),
                    radius = 1300f,
                ),
            )
        },
    )
}

@Composable
fun Pressable(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    shape: Shape = CircleShape,
    still: Color = Color.Transparent,
    lit: Color = Tone.active,
    gradient: Boolean = false,
    scale: Float = 1.05f,
    enabled: Boolean = true,
    onLongClick: (() -> Unit)? = null,
    interaction: MutableInteractionSource = remember { MutableInteractionSource() },
    content: @Composable BoxScope.(focused: Boolean) -> Unit,
) {
    val focused by interaction.collectIsFocusedAsState()
    Surface(
        onClick = onClick,
        onLongClick = onLongClick,
        enabled = enabled,
        modifier = modifier.alpha(if (enabled) 1f else 0.45f),
        shape = ClickableSurfaceDefaults.shape(shape),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = still,
            focusedContainerColor = if (gradient) Color.Transparent else lit,
            pressedContainerColor = if (gradient) Color.Transparent else lit,
            disabledContainerColor = still,
            contentColor = Tone.header,
            focusedContentColor = Color.White,
            pressedContentColor = Color.White,
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = scale),
        border = ClickableSurfaceDefaults.border(
            focusedBorder = Border(BorderStroke(FOCUS_RING.dp, Tone.focusRing), inset = FOCUS_RING.dp / 2, shape = shape),
            pressedBorder = Border(BorderStroke(FOCUS_RING.dp, Tone.focusRing), inset = FOCUS_RING.dp / 2, shape = shape),
            focusedDisabledBorder = Border.None,
        ),
        interactionSource = interaction,
    ) {
        if (gradient && focused) Box(Modifier.matchParentSize().background(Tone.mainKey, shape))
        content(focused)
    }
}

@Composable
fun Key(
    label: String,
    glyph: String? = null,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit,
) {
    Pressable(
        onClick = onClick,
        modifier = modifier.height(88.dp),
        still = Tone.raised.copy(alpha = 0.92f),
        gradient = true,
        enabled = enabled,
        onLongClick = onLongClick,
    ) { focused ->
        Row(
            Modifier.height(88.dp).padding(horizontal = 40.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            val ink = if (focused) Color.White else Tone.header
            if (glyph != null) Glyph(glyph, 32, ink)
            Words(label, 32, weight = FontWeight.SemiBold, color = ink, lines = 1)
        }
    }
}

@Composable
fun Tile(onClick: () -> Unit, modifier: Modifier = Modifier, onLongClick: (() -> Unit)? = null, content: @Composable BoxScope.(Boolean) -> Unit) {
    Pressable(
        onClick = onClick,
        modifier = modifier,
        shape = RoundedCornerShape(28.dp),
        still = Tone.section,
        lit = Tone.active,
        scale = 1.04f,
        onLongClick = onLongClick,
        content = content,
    )
}

@Composable
fun RowKey(onClick: () -> Unit, modifier: Modifier = Modifier, lit: Color = Tone.active, onLongClick: (() -> Unit)? = null, content: @Composable RowScope.(Boolean) -> Unit) {
    Pressable(onClick = onClick, modifier = modifier.fillMaxWidth(), shape = RoundedCornerShape(22.dp), lit = lit, scale = 1f, onLongClick = onLongClick) { focused ->
        Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) { content(focused) }
    }
}

@Composable
fun Pill(onClick: () -> Unit, modifier: Modifier = Modifier, content: @Composable RowScope.(Boolean) -> Unit) {
    Pressable(onClick = onClick, modifier = modifier, still = Tone.section, gradient = true) { focused ->
        Row(verticalAlignment = Alignment.CenterVertically) { content(focused) }
    }
}

@Composable
fun Face(id: String, name: String, size: Int = 48, lit: Boolean = false, modifier: Modifier = Modifier) {
    val faces = LocalModel.current.faces
    val known = faces.known[id]
    LaunchedEffect(known) { faces.want(id) }
    val ring = if (lit) Modifier.border((size * 0.1f).dp, Tone.live.copy(alpha = 0.6f), CircleShape) else Modifier
    Box(modifier.size(size.dp).then(ring).semantics { contentDescription = name }, contentAlignment = Alignment.Center) {
        when (val look = faces.look(id)) {
            is Faces.Look.Shown -> PictureView(look.picture, Modifier.size(size.dp).clip(CircleShape), fills = true)
            is Faces.Look.Emoji -> Box(
                Modifier.size(size.dp).background(Tone.faceLook(id).first.copy(alpha = 0.35f), CircleShape),
                contentAlignment = Alignment.Center,
            ) { Words(look.text, (size * 0.56f).toInt()) }
            null -> Image(
                painterResource(GeneratedFace.drawable(id)),
                contentDescription = null,
                modifier = Modifier.size(size.dp).clip(CircleShape),
                contentScale = ContentScale.Crop,
            )
        }
    }
}

object GeneratedFace {
    private val names = listOf("fox", "owl", "finch", "visor", "moon", "frog", "cat", "bear", "rabbit", "planet")
    private val drawables = mapOf(
        "fox" to R.drawable.face_fox, "owl" to R.drawable.face_owl, "finch" to R.drawable.face_finch,
        "visor" to R.drawable.face_visor, "moon" to R.drawable.face_moon, "frog" to R.drawable.face_frog,
        "cat" to R.drawable.face_cat, "bear" to R.drawable.face_bear, "rabbit" to R.drawable.face_rabbit,
        "planet" to R.drawable.face_planet,
    )

    fun hash(id: String): UInt {
        var hash = 2166136261u
        var at = 0
        while (at < id.length) {
            val point = id.codePointAt(at)
            val first = String(Character.toChars(point))[0].code.toUInt()
            hash = hash xor first
            hash *= 16777619u
            at += Character.charCount(point)
        }
        return hash
    }

    fun name(id: String): String = names[((hash(id) and 65535u) % names.size.toUInt()).toInt()]

    fun drawable(id: String): Int = drawables.getValue(name(id))
}

@Composable
fun LetterTile(id: String, name: String, size: Int = 88, icon: String? = null) {
    val faces = LocalModel.current.faces
    LaunchedEffect(icon) { faces.wantIcon(icon) }
    val picture = faces.icon(icon)
    val shape = RoundedCornerShape((size * 0.3f).dp)
    if (picture != null) {
        PictureView(picture, Modifier.size(size.dp).clip(shape), fills = true)
    } else {
        val (fill, ink) = Tone.faceLook(id)
        Box(Modifier.size(size.dp).background(fill, shape), contentAlignment = Alignment.Center) {
            Words(name.take(1).uppercase(), (size * 0.48f).toInt(), weight = FontWeight.Bold, color = ink)
        }
    }
}

@Composable
fun PictureView(picture: Picture, modifier: Modifier = Modifier, fills: Boolean = false) {
    val still = picture.still
    val moving = picture.moving
    if (still != null) {
        Image(still, null, modifier, contentScale = if (fills) ContentScale.Crop else ContentScale.Fit)
    } else if (moving != null) {
        MovingPicture(moving, modifier, fills)
    }
}

@Composable
private fun MovingPicture(drawable: Drawable, modifier: Modifier, fills: Boolean) {
    AndroidView(
        factory = { ImageView(it).apply { scaleType = if (fills) ImageView.ScaleType.CENTER_CROP else ImageView.ScaleType.FIT_CENTER } },
        update = { if (it.drawable !== drawable) it.setImageDrawable(drawable) },
        modifier = modifier,
    )
}

@Composable
fun WordsField(prompt: String, text: String, onText: (String) -> Unit, modifier: Modifier = Modifier, submit: () -> Unit) {
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    BasicTextField(
        value = text,
        onValueChange = onText,
        modifier = modifier
            .fillMaxWidth()
            .height(80.dp)
            .scale(if (focused) 1.02f else 1f)
            .then(if (focused) Modifier.shadow(24.dp, RoundedCornerShape(40.dp)) else Modifier)
            .background(if (focused) Color(0xFFE9EBF7) else Tone.section, RoundedCornerShape(40.dp)),
        textStyle = Type.style(30, color = if (focused) Tone.night else Tone.header),
        singleLine = true,
        interactionSource = interaction,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
        keyboardActions = KeyboardActions(onSend = { submit() }, onDone = { submit() }),
        cursorBrush = SolidColor(Tone.accent),
        decorationBox = { inner ->
            Box(Modifier.fillMaxSize().padding(horizontal = 32.dp), contentAlignment = Alignment.CenterStart) {
                if (text.isEmpty()) Words(prompt, 30, color = if (focused) Color(0xFF3A4066) else Tone.muted, lines = 1)
                inner()
            }
        },
    )
}

@Composable
fun Spinner(modifier: Modifier = Modifier) {
    val turn = androidx.compose.animation.core.rememberInfiniteTransition(label = "spin")
    val angle by turn.animateFloat(
        0f,
        360f,
        androidx.compose.animation.core.infiniteRepeatable(androidx.compose.animation.core.tween(900, easing = androidx.compose.animation.core.LinearEasing)),
        label = "angle",
    )
    androidx.compose.foundation.Canvas(modifier.size(64.dp)) {
        drawArc(
            Tone.accentLit,
            startAngle = angle,
            sweepAngle = 270f,
            useCenter = false,
            style = androidx.compose.ui.graphics.drawscope.Stroke(width = 6.dp.toPx(), cap = StrokeCap.Round),
        )
    }
}

@Composable
fun Dusk(modifier: Modifier = Modifier) {
    Box(
        modifier.fillMaxSize().drawBehind {
            drawRect(Brush.verticalGradient(listOf(Color(0xFF2B2F6E), Color(0xFF6A4F9C), Color(0xFFE58A7A), Color(0xFFF3C08A))))
            drawCircle(Color(0xFFFFE2B0), radius = size.height * 0.18f, center = Offset(size.width * 0.68f, size.height * 0.6f))
            drawOval(Color(0xFF171A38), topLeft = Offset(size.width * 0.3f - size.width * 0.55f, size.height * 1.08f - size.height * 0.35f), size = androidx.compose.ui.geometry.Size(size.width * 1.1f, size.height * 0.7f))
            drawOval(Color(0xFF0F1126), topLeft = Offset(size.width * 0.8f - size.width * 0.5f, size.height * 1.08f - size.height * 0.25f), size = androidx.compose.ui.geometry.Size(size.width, size.height * 0.5f))
        },
    )
}

@Composable
fun StarMark(size: Int) {
    Image(painterResource(R.drawable.commy_star), contentDescription = null, modifier = Modifier.size(size.dp))
}

private const val FOCUS_RING = 4
