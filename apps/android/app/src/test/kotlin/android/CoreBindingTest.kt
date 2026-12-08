package ee.dogsled.android

import app.BoardRegion
import app.Entrance
import app.Event
import app.ViewModel
import ee.dogsled.core.CoreFfi
import org.junit.Assert.assertEquals
import org.junit.Test

class CoreBindingTest {
    @Test
    fun `start exposes the Dogsled restore fence`() {
        CoreFfi().use { core ->
            core.update(Event.Start("http://127.0.0.1:8080").bincodeSerialize())
            val view = ViewModel.bincodeDeserialize(core.view())
            assertEquals(Entrance.RESTORING, view.entrance)
            assertEquals(view.identity, view.restore)
            assertEquals(BoardRegion.Loading, view.board)
        }
    }
}
