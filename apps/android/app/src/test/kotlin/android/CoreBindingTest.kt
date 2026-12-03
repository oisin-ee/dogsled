package ee.dogsled.android

import app.AuthOperation
import app.AuthResult
import app.Effect
import app.ErrorAction
import app.Event
import app.GreetingData
import app.GreetingRegion
import app.HttpResponse
import app.HttpResult
import app.Recovery
import app.Refresh
import app.Region
import app.RegionRendering
import app.RequestError
import app.Requests
import app.ViewError
import app.ViewModel
import app.regionRendering
import com.novi.serde.Bytes
import ee.dogsled.core.CoreFfi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** Exercises generated read projections through the real host JNI bridge, without shell services. */
class CoreBindingTest {
    @Test
    fun `greeting rendering preserves typed errors data refresh and recovery`() {
        CoreFfi().use { core ->
            val initial = core.start()
            assertEquals(GreetingRegion.Loading, core.viewModel().greeting)
            assertEquals(RegionRendering.Loading, core.viewModel().greeting.regionRendering)

            core.reply(initial, 503, """{"ServiceUnavailable":{"message":"private initial detail"}}""")
            val unavailable = core.viewModel().greeting as GreetingRegion.Failed
            val error = unavailable.value as RequestError.Unavailable
            val expectedView =
                ViewError(
                    "Temporarily unavailable",
                    "Try again later.",
                    listOf(ErrorAction("Retry", Recovery.Retry(Region.GREETING))),
                )
            assertEquals("private initial detail", error.message)
            assertEquals(expectedView, error.view)
            val failureRendering = unavailable.regionRendering as RegionRendering.CommonFailure
            assertEquals(error, failureRendering.value)
            assertSame(error, failureRendering.value)

            val retry =
                core.http(
                    Event.Recover(
                        error.view.actions
                            .single()
                            .recovery,
                    ),
                )
            assertEquals(RegionRendering.Loading, core.viewModel().greeting.regionRendering)
            core.reply(retry, 200, """{"message":"Hello"}""")
            val ready = core.viewModel().greeting as GreetingRegion.Ready
            val data: GreetingData = ready.data
            assertEquals(GreetingData("Hello"), data)
            assertEquals(Refresh.Idle, ready.refresh)
            assertSame(ready.refresh, (ready.regionRendering as RegionRendering.Ready).refresh)

            val refresh = core.http(Event.RefreshGreeting)
            val refreshing = core.viewModel().greeting as GreetingRegion.Ready
            assertEquals(data, refreshing.data)
            assertEquals(Refresh.Refreshing, refreshing.refresh)
            assertSame(refreshing.refresh, (refreshing.regionRendering as RegionRendering.Ready).refresh)
            core.reply(refresh, 503, """{"ServiceUnavailable":{"message":"private refresh detail"}}""")
            val retained = core.viewModel().greeting as GreetingRegion.Ready
            assertEquals(data, retained.data)
            val refreshFailure = retained.refresh as Refresh.Failed
            val refreshError = refreshFailure.value as RequestError.Unavailable
            assertEquals("private refresh detail", refreshError.message)
            assertEquals(expectedView, refreshError.view)
            assertSame(retained.refresh, (retained.regionRendering as RegionRendering.Ready).refresh)

            val denied =
                core.http(
                    Event.Recover(
                        refreshError.view.actions
                            .single()
                            .recovery,
                    ),
                )
            assertEquals(data, (core.viewModel().greeting as GreetingRegion.Ready).data)
            core.reply(denied, 403, """{"Forbidden":{"message":"private denial detail"}}""")
            val cleared = core.viewModel().greeting as GreetingRegion.Failed
            val denial = cleared.value as RequestError.Denied
            assertEquals("private denial detail", denial.message)
            assertEquals("No access", denial.view.title)
            assertSame(denial, (cleared.regionRendering as RegionRendering.CommonFailure).value)

            val signOut = core.dispatch(Event.Recover(Recovery.SignOut))
            val auth = signOut.filter { it.effect is Effect.Auth }.single()
            assertEquals(AuthOperation.SignOut, (auth.effect as Effect.Auth).value)
            assertTrue(signOut.any { it.effect is Effect.Render })
            assertTrue(signOut.all { it.effect is Effect.Auth || it.effect is Effect.Render })
            val signedOut = Requests.bincodeDeserialize(core.resolve(auth.id, AuthResult.Ok.bincodeSerialize())).value
            assertTrue(signedOut.any { it.effect is Effect.Render })
            assertTrue(signedOut.all { it.effect is Effect.Render })
            assertFalse(core.viewModel().signedIn)
            assertFalse(core.viewModel().greeting is GreetingRegion.Ready)
        }
    }

    @Test
    fun `start loads the greeting through the generated bridge`() {
        CoreFfi().use { core ->
            val request = core.start()
            core.reply(request, 200, """{"message":"Hello!"}""")
            val ready = core.viewModel().greeting as GreetingRegion.Ready
            assertEquals(GreetingData("Hello!"), ready.data)
            assertEquals(Refresh.Idle, ready.refresh)
        }
    }

    @Test
    fun `start waits for a session before requesting the greeting`() {
        CoreFfi().use { core ->
            val requests = core.dispatch(Event.Start("http://localhost"))
            assertTrue(requests.all { it.effect is Effect.Render })
            assertFalse(core.viewModel().signedIn)
            val request = core.http(Event.Session("token", "http://localhost"))
            core.reply(request, 200, """{"message":"Hello!"}""")
            assertTrue(core.viewModel().signedIn)
        }
    }

    private fun CoreFfi.start(): UInt {
        val requests =
            listOf(
                Event.Start("http://localhost"),
                Event.Session("token", "http://localhost"),
            ).flatMap { dispatch(it) }
        assertTrue(requests.all { it.effect is Effect.Http || it.effect is Effect.Render })
        val request = requests.filter { it.effect is Effect.Http }.single()
        val http = (request.effect as Effect.Http).value
        assertEquals("GET", http.method)
        assertEquals("http://localhost/api/greeting", http.url)
        val expectedAuthorization = listOf<String>("Bearer token")
        assertEquals(
            expectedAuthorization,
            http.headers.filter { it.name.equals("Authorization", ignoreCase = true) }.map { it.value },
        )
        return request.id
    }

    private fun CoreFfi.dispatch(event: Event) = Requests.bincodeDeserialize(update(event.bincodeSerialize())).value

    private fun CoreFfi.viewModel() = ViewModel.bincodeDeserialize(view())

    private fun CoreFfi.http(event: Event): UInt {
        val requests = dispatch(event)
        assertTrue(requests.all { it.effect is Effect.Http || it.effect is Effect.Render })
        return requests.filter { it.effect is Effect.Http }.single().id
    }

    private fun CoreFfi.reply(
        id: UInt,
        status: Int,
        body: String,
    ) {
        val response = HttpResult.Ok(HttpResponse(status.toUShort(), emptyList(), Bytes(body.toByteArray(Charsets.UTF_8))))
        val requests = Requests.bincodeDeserialize(resolve(id, response.bincodeSerialize())).value
        assertTrue(requests.any { it.effect is Effect.Render })
        assertTrue(requests.all { it.effect is Effect.Render })
    }
}
