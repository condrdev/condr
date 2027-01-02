package dev.condr.companion

import android.content.Intent
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import dev.condr.companion.demo.DemoScene
import org.junit.Rule

/** Opens demo scenes, and finds its way about them. */
abstract class SceneTest {
  @get:Rule val compose = createEmptyComposeRule()

  protected fun open(
    scene: String,
    vararg extras: Pair<String, String>,
  ): ActivityScenario<MainActivity> {
    // A scene that is open goes on where the test before left it.
    onApp { it.stores(DemoScene.EMPTY) }
    val intent =
      Intent(ApplicationProvider.getApplicationContext(), MainActivity::class.java)
        .putExtra("scene", scene)
    for ((key, value) in extras) intent.putExtra(key, value)
    return ActivityScenario.launch(intent)
  }

  protected fun onApp(act: (CompanionApplication) -> Unit) =
    InstrumentationRegistry.getInstrumentation().runOnMainSync {
      act(ApplicationProvider.getApplicationContext())
    }

  protected fun shows(text: String, substring: Boolean = false) {
    compose.waitUntil(5_000) {
      compose.onAllNodes(hasText(text, substring = substring)).fetchSemanticsNodes().isNotEmpty()
    }
  }

  /** A Request takes no tap for a moment after it came. */
  protected fun tap(tag: String) {
    compose.waitUntil(5_000) {
      compose.onAllNodes(hasTestTag(tag) and isEnabled()).fetchSemanticsNodes().isNotEmpty()
    }
    compose.onNodeWithTag(tag).performClick()
  }

  /** A field that has the focus is not typed in yet while the keyboard is on its way. */
  protected fun showsKeyboard() {
    compose.waitUntil(5_000) {
      var shown = false
      InstrumentationRegistry.getInstrumentation().runOnMainSync {
        shown =
          ActivityLifecycleMonitorRegistry.getInstance()
            .getActivitiesInStage(Stage.RESUMED)
            .mapNotNull { ViewCompat.getRootWindowInsets(it.window.decorView) }
            .any { it.isVisible(WindowInsetsCompat.Type.ime()) }
      }
      shown
    }
  }

  /** What a long press offers; a step may be called the same. */
  protected fun ofTheMenu(item: String) =
    compose.onNode(hasText(item) and hasAnyAncestor(isPopup()))
}
