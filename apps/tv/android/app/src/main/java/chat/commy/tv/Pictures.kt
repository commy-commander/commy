package chat.commy.tv

import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.util.Log
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.nio.ByteBuffer
import java.util.Base64
import java.util.concurrent.TimeUnit

class Picture(val still: ImageBitmap?, val moving: Drawable?, val width: Int, val height: Int) {
    val ratio: Float get() = width.toFloat() / maxOf(1, height)
}

object PictureData {
    fun bytes(reply: String): ByteArray? {
        val address = Json.parse(reply)?.text ?: return null
        val comma = address.indexOf(',')
        if (comma < 0) return null
        return runCatching { Base64.getDecoder().decode(address.substring(comma + 1)) }.getOrNull()
    }

    fun picture(data: ByteArray, side: Int): Picture? = runCatching {
        val source = ImageDecoder.createSource(ByteBuffer.wrap(data))
        val drawable = ImageDecoder.decodeDrawable(source) { decoder, info, _ ->
            val scale = minOf(1f, side.toFloat() / maxOf(info.size.width, info.size.height))
            decoder.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
        }
        if (drawable is AnimatedImageDrawable) {
            drawable.start()
            Picture(null, drawable, drawable.intrinsicWidth, drawable.intrinsicHeight)
        } else {
            val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
                val scale = minOf(1f, side.toFloat() / maxOf(info.size.width, info.size.height))
                decoder.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
            Picture(bitmap.asImageBitmap(), null, bitmap.width, bitmap.height)
        }
    }.getOrNull()
}

typealias CoreAsk = suspend (String, Map<String, Any?>) -> String

class Faces(private val scope: CoroutineScope) {
    sealed class Look {
        data class Emoji(val text: String) : Look()
        data class Shown(val picture: Picture) : Look()
    }

    data class Known(val avatar: String, val provider: String?)

    val pictures = mutableStateMapOf<String, Picture>()
    val known = mutableStateMapOf<String, Known>()
    var ask: CoreAsk? = null
    private val asked = mutableSetOf<String>()

    fun learn(members: List<MemberInfo>) {
        for (member in members) learn(member.id, member.avatar, member.avatarProvider)
    }

    fun learn(id: String, avatar: String?, provider: String?) {
        val next = avatar?.takeIf { it.isNotEmpty() }?.let { Known(it, provider) }
        if (known[id] == next) return
        if (next == null) known.remove(id) else known[id] = next
    }

    fun look(id: String): Look? {
        val found = known[id] ?: return null
        if (found.avatar.startsWith("emoji:")) return Look.Emoji(found.avatar.removePrefix("emoji:"))
        if (found.avatar.startsWith("blob:")) pictures[found.avatar.removePrefix("blob:")]?.let { return Look.Shown(it) }
        return null
    }

    fun want(id: String) {
        val found = known[id] ?: return
        if (!found.avatar.startsWith("blob:")) return
        val blob = found.avatar.removePrefix("blob:")
        val args = mutableMapOf<String, Any?>("blob" to blob)
        found.provider?.let { args["provider"] = it }
        fetch(blob, "get_profile_image", args)
    }

    fun icon(image: String?): Picture? = image?.let { pictures[it] }

    fun wantIcon(image: String?) {
        if (image.isNullOrEmpty()) return
        fetch(image, "fetch_server_image", mapOf("image" to image))
    }

    private fun fetch(key: String, cmd: String, args: Map<String, Any?>) {
        val ask = ask ?: return
        if (pictures.containsKey(key) || !asked.add(key)) return
        scope.launch {
            try {
                val reply = ask(cmd, args)
                val picture = withContext(Dispatchers.Default) { PictureData.bytes(reply)?.let { PictureData.picture(it, 256) } }
                if (picture == null) {
                    Log.e("commy.pictures", "a picture could not be read")
                    return@launch
                }
                if (pictures.size >= KEPT) pictures.clear()
                pictures[key] = picture
            } catch (problem: Exception) {
                Log.e("commy.pictures", "no picture: $problem")
                delay(20_000)
                asked.remove(key)
            }
        }
    }

    fun forget() {
        pictures.clear()
        known.clear()
        asked.clear()
    }

    private companion object {
        const val KEPT = 400
    }
}

class Expressions(private val scope: CoroutineScope) {
    val pictures = mutableStateMapOf<String, Picture>()
    var ask: CoreAsk? = null
    private val asked = mutableSetOf<String>()

    fun want(ref: String) {
        val ask = ask ?: return
        if (pictures.containsKey(ref) || !asked.add(ref)) return
        scope.launch {
            try {
                val reply = ask("fetch_expression", mapOf("blob" to ref))
                val picture = withContext(Dispatchers.Default) { PictureData.bytes(reply)?.let { PictureData.picture(it, 320) } }
                if (picture == null) {
                    Log.e("commy.pictures", "a picture could not be read")
                    return@launch
                }
                if (pictures.size >= KEPT) pictures.clear()
                pictures[ref] = picture
            } catch (problem: Exception) {
                Log.e("commy.pictures", "no picture: $problem")
                delay(15_000)
                asked.remove(ref)
            }
        }
    }

    private companion object {
        const val KEPT = 300
    }
}

class LinkedPictures(private val scope: CoroutineScope) {
    val pictures = mutableStateMapOf<String, Picture>()
    val failed = mutableStateMapOf<String, Boolean>()
    private val asked = mutableSetOf<String>()
    private val order = ArrayDeque<String>()
    private val http = OkHttpClient.Builder().callTimeout(30, TimeUnit.SECONDS).build()

    fun want(url: String) {
        if (pictures.containsKey(url) || !asked.add(url)) return
        scope.launch {
            val found = withContext(Dispatchers.IO) { load(url) }
            if (found == null) {
                failed[url] = true
                return@launch
            }
            pictures[url] = found
            order.addLast(url)
            if (order.size > KEPT) {
                val old = order.removeFirst()
                pictures.remove(old)
                asked.remove(old)
            }
        }
    }

    private fun load(url: String): Picture? = runCatching {
        val request = Request.Builder().url(url).header("accept", "image/gif,image/webp,image/png,image/jpeg,image/*;q=0.8").build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) return null
            val length = response.body.contentLength()
            if (length > MOST_BYTES) return null
            val data = response.body.bytes()
            if (data.size > MOST_BYTES) return null
            PictureData.picture(data, 640)
        }
    }.getOrNull()

    private companion object {
        const val KEPT = 40
        const val MOST_BYTES = 12_000_000
    }
}

class FrameDecoder(private val deliver: (Feed, String, ImageBitmap) -> Unit) {
    private val lock = Object()
    private var pending: Pair<Feed, String>? = null
    private var busy = false
    private val worker = java.util.concurrent.Executors.newSingleThreadExecutor { Thread(it, "commy-frames") }

    fun offer(feed: Feed, payload: String) {
        val start = synchronized(lock) {
            pending = feed to payload
            if (busy) false else {
                busy = true
                true
            }
        }
        if (start) worker.execute(::drain)
    }

    private fun drain() {
        while (true) {
            val next = synchronized(lock) {
                val taken = pending
                pending = null
                if (taken == null) busy = false
                taken
            } ?: return
            decode(next.second)?.let { deliver(next.first, it.first, it.second) }
        }
    }

    private fun decode(payload: String): Pair<String, ImageBitmap>? {
        val found = Json.parse(payload) ?: return null
        val user = found["user"]?.text ?: return null
        val data = runCatching { Base64.getDecoder().decode(found["jpeg"]?.text ?: return null) }.getOrNull() ?: return null
        val bitmap = android.graphics.BitmapFactory.decodeByteArray(data, 0, data.size) ?: return null
        return user to bitmap.asImageBitmap()
    }
}
