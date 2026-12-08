package chat.commy.tv

import kotlinx.coroutines.delay
import kotlin.math.max
import kotlin.math.min

data class SignInCode(val userCode: String, val approvalAddress: String)

sealed class SignInProblem(message: String) : Exception(message) {
    class Unreachable : SignInProblem("unreachable")
    class Refused(val words: String) : SignInProblem(words)
}

interface SignInWeb {
    suspend fun get(url: String): String?
    suspend fun post(url: String, body: String): String?
}

class DeviceSignIn(
    private val server: String,
    private val web: SignInWeb,
    private val now: () -> Long = System::currentTimeMillis,
    private val sleep: suspend (Long) -> Unit = { delay(it) },
) {
    private data class Device(val clientId: String, val codeEndpoint: String, val tokenEndpoint: String)

    private val root = server.trimEnd('/')

    private suspend fun post(address: String, body: Map<String, String>): Json {
        val reply = web.post(address, Json.encode(body)) ?: throw SignInProblem.Unreachable()
        return Json.parse(reply)?.takeIf { it is Json.Fields } ?: throw SignInProblem.Refused("Unexpected reply from the account server.")
    }

    private suspend fun discovery(): Device {
        val reply = web.get("$root/.well-known/commy-auth.json") ?: throw SignInProblem.Unreachable()
        val device = Json.parse(reply)?.get("deviceAuthorization")
        val clientId = device?.get("clientId")?.text
        val codeEndpoint = device?.get("deviceCodeEndpoint")?.text
        val tokenEndpoint = device?.get("tokenEndpoint")?.text
        if (clientId == null || codeEndpoint == null || tokenEndpoint == null) {
            throw SignInProblem.Refused("This account server does not offer TV sign-in.")
        }
        return Device(clientId, codeEndpoint, tokenEndpoint)
    }

    suspend fun run(showCode: suspend (SignInCode) -> Unit): String {
        val device = discovery()
        val code = post(device.codeEndpoint, mapOf("client_id" to device.clientId))
        val deviceCode = code["device_code"]?.text
        val userCode = code["user_code"]?.text
        val plainAddress = code["verification_uri"]?.text
        val expiresIn = code["expires_in"]?.number
        if (deviceCode == null || userCode == null || plainAddress == null || expiresIn == null) {
            throw SignInProblem.Refused("Unexpected reply from the account server.")
        }
        val address = code["verification_uri_complete"]?.text ?: plainAddress
        if (!address.startsWith("$root/")) throw SignInProblem.Refused("The account server sent an unexpected approval address.")
        showCode(SignInCode(userCode, address))
        var interval = min(max(code["interval"]?.number?.toLong() ?: 5, 1), 30)
        val deadline = now() + min(expiresIn.toLong(), 1800) * 1000
        while (now() < deadline) {
            sleep(interval * 1000)
            val answer = try {
                post(
                    device.tokenEndpoint,
                    mapOf(
                        "grant_type" to "urn:ietf:params:oauth:grant-type:device_code",
                        "device_code" to deviceCode,
                        "client_id" to device.clientId,
                    ),
                )
            } catch (_: SignInProblem) {
                continue
            }
            answer["access_token"]?.text?.let { return it }
            when (answer["error"]?.text) {
                null, "authorization_pending" -> continue
                "slow_down" -> interval = min(interval + 5, 30)
                "access_denied" -> throw SignInProblem.Refused("Sign-in was declined.")
                "expired_token" -> throw SignInProblem.Refused("The sign-in code expired. Start again.")
                else -> throw SignInProblem.Refused("The account server refused the sign-in.")
            }
        }
        throw SignInProblem.Refused("The sign-in code expired. Start again.")
    }
}
