package chat.commy.tv

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import uniffi.commy_tv.TvHost
import uniffi.commy_tv.TvHostException
import uniffi.commy_tv.TvStorageAnswer
import java.util.concurrent.TimeUnit

class Web(private val server: String) : SignInWeb {
    private val http = OkHttpClient.Builder().callTimeout(30, TimeUnit.SECONDS).cookieJar(okhttp3.CookieJar.NO_COOKIES).build()

    fun client(waitMs: Long?): OkHttpClient = if (waitMs == null) http else http.newBuilder().callTimeout(waitMs, TimeUnit.MILLISECONDS).build()

    fun address(path: String): HttpUrl? {
        if (path.startsWith("https://") || path.startsWith("http://")) return path.toHttpUrlOrNull()
        return server.toHttpUrlOrNull()?.resolve(path)
    }

    fun ownServer(url: HttpUrl): Boolean {
        val own = server.toHttpUrlOrNull() ?: return false
        return url.scheme == own.scheme && url.host == own.host && url.port == own.port
    }

    suspend fun send(request: Request, waitMs: Long? = null): Pair<Int, ByteArray>? = withContext(Dispatchers.IO) {
        runCatching { client(waitMs).newCall(request).execute().use { it.code to it.body.bytes() } }.getOrNull()
    }

    override suspend fun get(url: String): String? {
        val address = url.toHttpUrlOrNull() ?: return null
        return send(Request.Builder().url(address).build())?.second?.toString(Charsets.UTF_8)
    }

    override suspend fun post(url: String, body: String): String? {
        val address = url.toHttpUrlOrNull() ?: throw SignInProblem.Refused("The account server sent a bad address.")
        val request = Request.Builder().url(address).post(body.toRequestBody(JSON)).build()
        return send(request)?.second?.toString(Charsets.UTF_8)
    }

    companion object {
        val JSON = "application/json".toMediaType()
    }
}

class CoreHost(
    private val web: Web,
    private val store: SecretStore,
    private val speakers: Speakers,
    private val onEvent: (String, String) -> Unit,
) : TvHost {
    override suspend fun request(method: String, path: String, body: String?): String? {
        val url = web.address(path) ?: return null
        val builder = Request.Builder().url(url)
        val payload = body?.toRequestBody(Web.JSON)
        builder.method(method, payload ?: if (method == "POST" || method == "PUT" || method == "PATCH") ByteArray(0).toRequestBody(null) else null)
        if (web.ownServer(url)) store.read(SESSION_TOKEN_KEY)?.let { builder.header("authorization", "Bearer $it") }
        val (status, data) = web.send(builder.build()) ?: throw TvHostException.Unreachable()
        return "$status\n${data.toString(Charsets.UTF_8)}"
    }

    override suspend fun fetchBytes(url: String, waitMs: UInt?): ByteArray? {
        val address = url.toHttpUrlOrNull() ?: return null
        val (status, data) = web.send(Request.Builder().url(address).build(), (waitMs ?: 15_000u).toLong()) ?: return null
        return if (status in 200..299) data else null
    }

    override suspend fun putBytes(url: String, body: ByteArray, waitMs: UInt?): Boolean {
        val address = url.toHttpUrlOrNull() ?: return false
        val (status, _) = web.send(Request.Builder().url(address).put(body.toRequestBody(null)).build(), (waitMs ?: 30_000u).toLong()) ?: return false
        return status in 200..299
    }

    override suspend fun storageRequest(method: String, url: String, headers: String, body: ByteArray, waitMs: UInt): TvStorageAnswer? {
        val address = url.toHttpUrlOrNull() ?: return TvStorageAnswer(0u, null)
        val builder = Request.Builder().url(address)
        Json.parse(headers)?.fields?.forEach { (name, value) -> value.text?.let { builder.header(name, it) } }
        val payload = if (body.isNotEmpty()) body.toRequestBody(null) else if (method == "POST" || method == "PUT" || method == "PATCH") ByteArray(0).toRequestBody(null) else null
        builder.method(method, payload)
        val (status, data) = web.send(builder.build(), waitMs.toLong()) ?: return TvStorageAnswer(0u, null)
        return TvStorageAnswer(status.coerceIn(0, 65_535).toUShort(), if (method == "HEAD") null else data)
    }

    override fun load(key: String): String? = store.read("core.$key")

    override fun save(key: String, value: String) = store.write("core.$key", value)

    override fun remove(key: String) = store.remove("core.$key")

    override fun emit(event: String, payload: String) = onEvent(event, payload)

    override suspend fun copyLoad(): String? = null

    override suspend fun copyWrite(changes: String): Boolean = false

    override suspend fun copyClear() = Unit

    override suspend fun startVoice(): Boolean {
        speakers.start()
        return speakers.micOn
    }

    override fun stopVoice() = speakers.stop()

    override fun playVoice(peer: String, pcm: List<Short>) = speakers.play(peer, pcm.toShortArray())

    companion object {
        const val SESSION_TOKEN_KEY = "commy.tv.session-token"
    }
}
