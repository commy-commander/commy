package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class JsonTest {
    @Test
    fun readsNestedFields() {
        val json = Json.parse("""{"a":{"b":[1,"two",true,null]}}""")!!
        val items = json["a"]!!["b"]!!.items
        assertEquals(1.0, items[0].number)
        assertEquals("two", items[1].text)
        assertEquals(true, items[2].flag)
        assertTrue(items[3] is Json.Null)
    }

    @Test
    fun treatsNullFieldsAsAbsent() {
        val json = Json.parse("""{"gone":null}""")!!
        assertNull(json["gone"])
        assertNull(json["missing"])
    }

    @Test
    fun badTextGivesNothing() {
        assertNull(Json.parse("{not json"))
    }

    @Test
    fun encodesWholeNumbersWithoutFraction() {
        assertEquals("""{"n":3,"f":1.5,"s":"x","l":[true]}""", Json.encode(mapOf("n" to 3.0, "f" to 1.5, "s" to "x", "l" to listOf(true))))
    }

    @Test
    fun plainRoundTrips() {
        val text = """{"slot":2,"title":"Hi","by":"u1"}"""
        assertEquals(text, Json.encode(Json.parse(text)!!.plain))
    }
}
