package ee.dogsled.android

import android.app.Application
import app.Event
import io.github.jan.supabase.auth.Auth
import io.github.jan.supabase.auth.auth
import io.github.jan.supabase.auth.status.SessionStatus
import io.github.jan.supabase.createSupabaseClient
import io.ktor.client.engine.okhttp.OkHttp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

class SampleApplication : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val supabase by lazy {
        createSupabaseClient(BuildConfig.SUPABASE_URL, BuildConfig.SUPABASE_PUBLISHABLE_KEY) {
            httpEngine = OkHttp.create()
            install(Auth) {
                scheme = "dogsled"
                host = "auth"
            }
        }
    }
    val core by lazy { CoreRuntime(supabase) }

    override fun onCreate() {
        super.onCreate()
        core.dispatch(Event.Start(BuildConfig.API_URL))
        scope.launch {
            supabase.auth.sessionStatus.collect { status ->
                when (status) {
                    is SessionStatus.Authenticated -> core.dispatch(Event.Session(status.session.accessToken, BuildConfig.API_URL))
                    is SessionStatus.NotAuthenticated -> core.dispatch(Event.Session(null, BuildConfig.API_URL))
                    is SessionStatus.Initializing, is SessionStatus.RefreshFailure -> Unit
                }
            }
        }
    }
}
