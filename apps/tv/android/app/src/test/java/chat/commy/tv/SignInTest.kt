package chat.commy.tv

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class SignInTest {
    private class FakeWeb(private val answers: MutableList<String?>, private val code: String) : SignInWeb {
        val posts = mutableListOf<String>()

        override suspend fun get(url: String): String =
            """{"deviceAuthorization":{"clientId":"tv","deviceCodeEndpoint":"https://acct.test/code","tokenEndpoint":"https://acct.test/token"}}"""

        override suspend fun post(url: String, body: String): String? {
            posts += url
            if (url.endsWith("/code")) return code
            return answers.removeAt(0)
        }
    }

    private val goodCode = """{"device_code":"d","user_code":"ABCD1234","verification_uri":"https://acct.test/device","expires_in":600,"interval":5}"""

    @Test
    fun pollsUntilApproved() = runBlocking {
        var clock = 0L
        val waits = mutableListOf<Long>()
        val web = FakeWeb(mutableListOf("""{"error":"authorization_pending"}""", """{"error":"slow_down"}""", """{"access_token":"tok"}"""), goodCode)
        var shown: SignInCode? = null
        val token = DeviceSignIn("https://acct.test", web, { clock }, { clock += it; waits += it }).run { shown = it }
        assertEquals("tok", token)
        assertEquals("ABCD1234", shown?.userCode)
        assertEquals(listOf(5_000L, 5_000L, 10_000L), waits)
    }

    @Test
    fun refusesAForeignApprovalAddress() = runBlocking {
        val code = """{"device_code":"d","user_code":"X","verification_uri":"https://elsewhere.test/device","expires_in":600}"""
        try {
            DeviceSignIn("https://acct.test", FakeWeb(mutableListOf(), code), { 0L }, {}).run {}
            fail()
        } catch (problem: SignInProblem.Refused) {
            assertTrue(problem.words.contains("unexpected approval address"))
        }
    }

    @Test
    fun declinedSignInStops() = runBlocking {
        try {
            DeviceSignIn("https://acct.test", FakeWeb(mutableListOf("""{"error":"access_denied"}"""), goodCode), { 0L }, {}).run {}
            fail()
        } catch (problem: SignInProblem.Refused) {
            assertEquals("Sign-in was declined.", problem.words)
        }
    }

    @Test
    fun runsOutWhenTheCodeExpires() = runBlocking {
        var clock = 0L
        val web = FakeWeb(MutableList(1000) { """{"error":"authorization_pending"}""" }, goodCode)
        try {
            DeviceSignIn("https://acct.test", web, { clock }, { clock += it }).run {}
            fail()
        } catch (problem: SignInProblem.Refused) {
            assertEquals("The sign-in code expired. Start again.", problem.words)
        }
    }
}
