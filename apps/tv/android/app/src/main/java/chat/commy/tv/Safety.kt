package chat.commy.tv

data class ReportTarget(
    val user: String,
    val name: String,
    val place: Place,
    val serverId: String? = null,
    val channelId: String? = null,
    val messageId: String? = null,
    val canMessage: Boolean = false,
) {
    enum class Place { Server, Dm }
}

enum class ReportReason(val wire: String, val words: String) {
    Spam("spam", "Spam or scams"),
    Harassment("harassment", "Harassment or hate"),
    Inappropriate("inappropriate", "Inappropriate content"),
    Impersonation("impersonation", "Impersonation"),
    Other("other", "Something else"),
}

sealed class SafetyStep {
    abstract val target: ReportTarget

    data class Menu(override val target: ReportTarget) : SafetyStep()
    data class Reasons(override val target: ReportTarget) : SafetyStep()
    data class ConfirmBlock(override val target: ReportTarget) : SafetyStep()
    data class Done(override val target: ReportTarget, val words: String, val offerBlock: Boolean) : SafetyStep()
}

object BlockWords {
    fun title(name: String): String = "Block $name?"
    const val BODY = "They will not be able to send you direct messages, and their messages in servers will be collapsed for you. They will not be told."
}

object ReportSent {
    fun words(reply: String): String {
        val sent = Json.parse(reply)
        val owner = sent?.get("owner")?.flag == true
        val host = sent?.get("host")
        val name = host?.get("operator")?.text ?: "the sync server"
        val contact = host?.get("contact")?.text?.let { " Contact them at $it." } ?: ""
        return when {
            host != null && owner -> "Report sent to the server's owner and moderators and to $name.$contact"
            host != null -> "Report sent to $name.$contact"
            owner -> "Report sent to the server's owner and moderators. The sync server could not take it right now."
            else -> "Report sent"
        }
    }
}

object SafetyView {
    fun blocked(reply: String): Set<String> =
        Json.parse(reply)?.get("blocked")?.items?.mapNotNull { it["id"]?.text }?.toSet() ?: emptySet()
}
