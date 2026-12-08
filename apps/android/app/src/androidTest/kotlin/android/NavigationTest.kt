package ee.dogsled.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.FontScale
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.then
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import app.Event
import app.Submission
import ee.dogsled.android.designsystem.theme.BrandTheme
import ee.dogsled.android.shell.AccountMenu
import ee.dogsled.android.shell.BrandScaffold
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/**
 * The real scaffold with two plain destinations, on a compact and an expanded
 * width, at normal and 200% text. The core is not involved: the scaffold takes
 * its destinations from the caller.
 */
@RunWith(Parameterized::class)
class NavigationTest(
    private val width: Int,
    private val fontScale: Float,
) {
    @get:Rule
    val compose = createComposeRule()

    private val events = mutableListOf<Event>()
    private var backs = 0

    @Test
    fun destinationsSelectAndKeepBackAndAccountReachable() {
        mount(destinations = true)
        val labels = listOf("Overview", "Details")
        compose.onNodeWithText(labels[0]).assertIsSelected().assertIsDisplayed()
        compose.onNodeWithText(labels[1]).assertIsDisplayed()
        compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected)).assertCountEquals(2)
        for (label in labels) {
            compose.onNodeWithText(label).performClick()
            compose.onNodeWithText(label).assertIsSelected()
            compose.onNodeWithContentDescription(text(R.string.back)).assertIsDisplayed()
            assertAccountActions()
        }
        compose.onNodeWithContentDescription(text(R.string.back)).performClick()
        compose.runOnIdle { assertEquals(1, backs) }
        compose.onNodeWithContentDescription(text(R.string.account)).performClick()
        compose.onNodeWithText(text(R.string.sign_out)).assertIsDisplayed().performClick()
        compose.runOnIdle { assertEquals(listOf<Event>(Event.SignOut), events) }
    }

    @Test
    fun contentTouchesTheNavigationEdgeWithoutAppliedInsetsTwice() {
        mount(destinations = true)
        // The suite consumes the navigation edge once. Content abuts that edge,
        // rather than applying the navigation inset for a second time.
        val navigation =
            compose
                .onNode(
                    SemanticsMatcher.keyIsDefined(SemanticsProperties.SelectableGroup) and
                        hasAnyDescendant(hasText("Overview")),
                ).fetchSemanticsNode()
                .boundsInRoot
        val content = compose.onNodeWithTag("screen-content").fetchSemanticsNode().boundsInRoot
        if (width < 840) {
            assertEquals(navigation.top, content.bottom, 1f)
        } else {
            assertEquals(navigation.right, content.left, 1f)
        }
        assertTrue(content.top > 0f)
    }

    @Test
    fun noDestinationsShowNoBarOrRail() {
        mount(destinations = false)
        compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected)).assertCountEquals(0)
        assertAccountActions()
        compose.onNodeWithTag("screen-content").assertIsDisplayed()
        compose.onAllNodesWithContentDescription(text(R.string.back)).assertCountEquals(1)
    }

    private fun mount(destinations: Boolean) {
        compose.setContent {
            DeviceConfigurationOverride(
                DeviceConfigurationOverride.ForcedSize(DpSize(width.dp, 900.dp)) then
                    DeviceConfigurationOverride.FontScale(fontScale),
            ) {
                var selected by remember { mutableIntStateOf(0) }
                BrandTheme {
                    BrandScaffold(
                        title = "Sample",
                        onBack = { backs += 1 },
                        actions = { AccountMenu(Submission.Idle, events::add) },
                        destinations =
                            if (destinations) {
                                {
                                    listOf("Overview", "Details").forEachIndexed { index, label ->
                                        item(
                                            selected = selected == index,
                                            onClick = { selected = index },
                                            icon = { Icon(painterResource(R.drawable.symbol_account), contentDescription = null) },
                                            label = { Text(label) },
                                        )
                                    }
                                }
                            } else {
                                null
                            },
                    ) { modifier ->
                        Box(modifier.fillMaxSize().testTag("screen-content"))
                    }
                }
            }
        }
    }

    private fun assertAccountActions() {
        val accountActions = listOf<String>(text(R.string.account))
        compose.onAllNodesWithContentDescription("Account").assertCountEquals(accountActions.size)
        compose.onAllNodesWithText("Sign out").assertCountEquals(0)
        compose.onNodeWithContentDescription(text(R.string.account)).assertIsDisplayed()
    }

    private fun text(id: Int): String = InstrumentationRegistry.getInstrumentation().targetContext.getString(id)

    companion object {
        @JvmStatic
        @Parameterized.Parameters(name = "width {0}, font scale {1}")
        fun cases(): List<Array<Any>> = listOf(400, 1000).flatMap { width -> listOf(1f, 2f).map { arrayOf(width, it) } }
    }
}
