package chat.commy.tv

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlin.math.abs

sealed class Json {
    data object Null : Json()
    data class Flag(val value: Boolean) : Json()
    data class Number(val value: Double) : Json()
    data class Text(val value: String) : Json()
    data class Items(val values: List<Json>) : Json()
    data class Fields(val values: Map<String, Json>) : Json()

    operator fun get(key: String): Json? {
        val found = (this as? Fields)?.values?.get(key) ?: return null
        return if (found == Null) null else found
    }

    val text: String? get() = (this as? Text)?.value
    val number: Double? get() = (this as? Number)?.value
    val flag: Boolean? get() = (this as? Flag)?.value
    val items: List<Json> get() = (this as? Items)?.values ?: emptyList()
    val fields: Map<String, Json> get() = (this as? Fields)?.values ?: emptyMap()

    val kind: String
        get() = when (this) {
            is Text -> value
            is Fields -> values.keys.sorted().firstOrNull() ?: "empty"
            else -> "other"
        }

    val plain: Any?
        get() = when (this) {
            Null -> null
            is Flag -> value
            is Number -> if (value % 1.0 == 0.0 && abs(value) < 9e15) value.toLong() else value
            is Text -> value
            is Items -> values.map { it.plain }
            is Fields -> values.mapValues { it.value.plain }
        }

    override fun toString(): String = encode(plain)

    companion object {
        fun parse(text: String): Json? = runCatching { from(kotlinx.serialization.json.Json.parseToJsonElement(text)) }.getOrNull()

        fun of(value: Any?): Json = when (value) {
            null -> Null
            is Json -> value
            is Boolean -> Flag(value)
            is Int -> Number(value.toDouble())
            is Long -> Number(value.toDouble())
            is Float -> Number(value.toDouble())
            is Double -> Number(value)
            is String -> Text(value)
            is Map<*, *> -> Fields(value.entries.associate { it.key.toString() to of(it.value) })
            is Iterable<*> -> Items(value.map { of(it) })
            is Array<*> -> Items(value.map { of(it) })
            else -> Text(value.toString())
        }

        fun encode(value: Any?): String = element(of(value)).toString()

        private fun from(element: JsonElement): Json = when (element) {
            JsonNull -> Null
            is JsonPrimitive -> when {
                element.isString -> Text(element.content)
                element.booleanOrNull != null -> Flag(element.booleanOrNull!!)
                else -> element.doubleOrNull?.let { Number(it) } ?: Null
            }
            is JsonArray -> Items(element.map(::from))
            is JsonObject -> Fields(element.mapValues { from(it.value) })
        }

        private fun element(json: Json): JsonElement = when (json) {
            Null -> JsonNull
            is Flag -> JsonPrimitive(json.value)
            is Number -> {
                val value = json.value
                if (value % 1.0 == 0.0 && abs(value) < 9e15) JsonPrimitive(value.toLong()) else JsonPrimitive(value)
            }
            is Text -> JsonPrimitive(json.value)
            is Items -> JsonArray(json.values.map(::element))
            is Fields -> JsonObject(json.values.mapValues { element(it.value) })
        }
    }
}
