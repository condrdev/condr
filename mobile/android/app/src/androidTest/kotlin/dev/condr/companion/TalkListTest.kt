package dev.condr.companion

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** What is read stays where it is while an Agent writes (ADR 0115). */
class TalkListTest : SceneTest() {
  private val arrow
    get() = compose.onAllNodesWithContentDescription("Go to the end").fetchSemanticsNodes()

  /** Nothing that is read moves for as long as it takes to write a few lines. */
  private fun rests(what: String) {
    fun place() =
      compose
        .onNode(hasText("All tests and clippy pass", substring = true))
        .fetchSemanticsNode()
        .positionInRoot
        .y
    val was = place()
    repeat(20) {
      Thread.sleep(100)
      assertEquals(what, was, place(), 1f)
      assertTrue("$what: it is at the end again", arrow.isNotEmpty())
    }
  }

  /** The end of what is written stays in sight, so it grows there. */
  @Test
  fun whatIsReadStaysAsTheAnswerBelowGrows() {
    open("chat", "chat" to "writing").use {
      shows("word 3 of the answer", substring = true)
      val list = compose.onNodeWithTag("conversation")
      list.performTouchInput {
        down(center)
        repeat(5) { moveBy(Offset(0f, 30f)) }
      }
      rests("under a finger")
      list.performTouchInput { up() }
      rests("let go of")
    }
  }

  @Test
  fun theArrowTakesWhatLandsJustBesideItToo() {
    open("chat", "chat" to "writing").use {
      shows("word 3 of the answer", substring = true)
      for ((x, y) in listOf(0.5f to 0.5f, -0.2f to 0.5f, 0.5f to 1.2f, 0.9f to 0.9f)) {
        compose.onNodeWithTag("conversation").performTouchInput { swipeDown() }
        compose.waitUntil(5_000) { arrow.isNotEmpty() }
        compose.onNodeWithContentDescription("Go to the end").performTouchInput {
          click(Offset(width * x, height * y))
        }
        compose.waitUntil(3_000) { arrow.isEmpty() }
        Thread.sleep(700)
        assertTrue("$x, $y: it did not stay at the end", arrow.isEmpty())
      }
    }
  }
}
