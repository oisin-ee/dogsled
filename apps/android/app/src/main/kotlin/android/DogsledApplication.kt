package ee.dogsled.android

import android.app.Application
import ee.dogsled.android.pairing.DirectOrigin
import ee.dogsled.android.pairing.PairStore

class DogsledApplication : Application() {
    internal val core by lazy { CoreRuntime(DirectOrigin.configured(BuildConfig.API_URL), PairStore(this)) }
}
