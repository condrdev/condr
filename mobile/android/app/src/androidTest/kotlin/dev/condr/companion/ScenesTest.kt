package dev.condr.companion

import android.content.Intent
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import dev.condr.companion.demo.DemoScene
import org.junit.Rule
import org.junit.Test
import uniffi.condr_mobile.ChatAnswer

private const val LAST_MESSAGE = "Do the first, and add a test while you are at it."

/** Every demo scene opens on what it is for, as the iOS app's UI tests check (ADR 0048). */
class ScenesTest {
  @get:Rule val compose = createEmptyComposeRule()

  private fun open(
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

  private fun onApp(act: (CompanionApplication) -> Unit) =
    InstrumentationRegistry.getInstrumentation().runOnMainSync {
      act(ApplicationProvider.getApplicationContext())
    }

  private fun shows(text: String, substring: Boolean = false) {
    compose.waitUntil(5_000) {
      compose.onAllNodes(hasText(text, substring = substring)).fetchSemanticsNodes().isNotEmpty()
    }
  }

  @Test
  fun welcomeOffersPairing() {
    open("welcome").use {
      shows("Pair with your computer")
      compose.onNodeWithText("Pair with your computer").assertIsDisplayed()
    }
  }

  @Test
  fun pairOffersTheQrCodeThePairingCodeAndTheDemo() {
    open("pair").use {
      shows("Show the pairing code on your computer")
      shows("Enter a code", substring = true)
      shows("Try demo", substring = true)
    }
  }

  @Test
  fun agentsListsWhatNeedsYou() {
    open("agents").use {
      shows("Needs you")
      shows("Implement statistics page")
      shows("Add usage chart")
    }
  }

  @Test
  fun emptyHasNothingNeedingYou() {
    open("empty").use { shows("Nothing needs you") }
  }

  @Test
  fun devicesListsEveryComputer() {
    open("devices").use {
      shows("macmini")
      shows("studio")
      shows("Pair a computer")
    }
  }

  /**
   * The Device's page offers what the phone can do to its Workspaces (ADR 0112); the demo computer
   * refuses it, and the form stays to say so.
   */
  @Test
  fun aWorkspaceIsManagedFromItsDevice() {
    open("device").use {
      compose.onNodeWithContentDescription("New workspace").performClick()
      compose.onNodeWithText("Folder").performClick()
      shows("condr")
      compose.onNodeWithText("Choose").performClick()
      compose.onNodeWithTag("confirm").performClick()
      shows("Pair a computer first.")
      compose.onNodeWithContentDescription("Cancel").performClick()
      compose.onNodeWithContentDescription("condr actions").performClick()
      for (action in listOf("New terminal", "New worktree", "Rename", "Pin", "Close workspace")) {
        shows(action)
      }
      compose.onNodeWithText("Remove worktree").assertDoesNotExist()
    }
  }

  @Test
  fun offlineSaysWhyTheComputerIsOutOfReach() {
    open("offline").use {
      shows("Can't reach studio")
      shows("Try again")
    }
  }

  @Test
  fun aTerminalThePhoneGaveUpOnSaysWhy() {
    open("dropped").use {
      shows("Can't reach macmini")
      shows("Try again")
    }
  }

  @Test
  fun terminalShowsThePaneAndItsKeys() {
    open("terminal").use {
      shows("Implement statistics page")
      shows("Reply, or pick with", substring = true)
      shows("esc")
    }
  }

  @Test
  fun terminalErrorShowsTheErrorToast() {
    open("terminal-error").use { shows("Couldn't send to macmini", substring = true) }
  }

  @Test
  fun bannerOffersToOpenThePane() {
    open("banner").use {
      shows("Claude needs you")
      shows("Open")
    }
  }

  @Test
  fun lockAsksToUnlock() {
    open("lock").use { shows("Unlock") }
  }

  @Test
  fun settingsNamesThePhone() {
    open("settings").use {
      shows("Text size")
      shows("If you lose this phone")
    }
  }

  @Test
  fun pairedShowsTheNewComputer() {
    open("paired").use {
      shows("Paired with macmini")
      shows("Show my agents")
    }
  }

  private fun chat(state: String, test: () -> Unit) =
    open("chat", "chat" to state).use {
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("conversation").fetchSemanticsNodes().isNotEmpty()
      }
      test()
    }

  /** A Request takes no tap for a moment after it came. */
  private fun tap(tag: String) {
    compose.waitUntil(5_000) {
      compose.onAllNodes(hasTestTag(tag) and isEnabled()).fetchSemanticsNodes().isNotEmpty()
    }
    compose.onNodeWithTag(tag).performClick()
  }

  /** The sample Chat asks three things one after another, and what is answered stays answered. */
  @Test
  fun whatAChatWaitsForIsAnsweredInTheComposersPlace() {
    chat("asks") {
      shows("git push origin preview-reconnect", substring = true)
      compose.onNodeWithTag("message").assertDoesNotExist()
      tap("allow")
      shows("How should stale content look?")
      compose.onNodeWithTag("next").assertIsNotEnabled()
      compose.onNodeWithText("Dimmed").performClick()
      tap("next")
      shows("Plan review")
      tap("deny")
      compose.onNodeWithTag("reason").performTextInput("Shorter")
      compose.onNodeWithTag("deny now").performClick()
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("request").fetchSemanticsNodes().isEmpty()
      }
      compose.onNodeWithTag("message").assertIsDisplayed()
    }
  }

  /** One is answered elsewhere while its reason is typed, and another takes its place. */
  @Test
  fun aRequestThatComesWhileAReasonIsTypedTakesNoTap() {
    chat("asks") {
      tap("deny")
      compose.onNodeWithTag("reason").performClick()
      compose.onNodeWithTag("reason").performTextInput("Not")
      onApp { it.current()?.session?.chat?.answer("push", ChatAnswer.Option("yes")) }
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("request bar").fetchSemanticsNodes().isNotEmpty()
      }
      compose.onNodeWithTag("next").assertDoesNotExist()
      compose.onNodeWithTag("message").assertIsDisplayed()
    }
  }

  @Test
  fun aRequestThatTakesAnothersPlaceIsNotAnsweredAtOnce() {
    chat("together") {
      shows("+2")
      tap("allow")
      compose.onNodeWithTag("allow").assertIsNotEnabled()
      tap("allow")
      shows("How should stale content look?")
      compose.onNodeWithText("+1").assertDoesNotExist()
    }
  }

  @Test
  fun aFormWithNothingToFillInIsAnsweredAllTheSame() {
    chat("form") {
      shows("Sign in in the browser", substring = true)
      tap("next")
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("request").fetchSemanticsNodes().isEmpty()
      }
    }
  }

  @Test
  fun aHandoverThatFailedOffersTheWayBackAndNoComposer() {
    chat("stuck") {
      shows("The terminal kept the conversation open")
      compose.onNodeWithText("Go back to terminal").assertIsDisplayed()
      compose.onNodeWithTag("message").assertDoesNotExist()
    }
  }

  @Test
  fun aConversationThatComesBackSaysSo() {
    chat("restoring") {
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("restoring").fetchSemanticsNodes().isNotEmpty()
      }
      compose.onNodeWithTag("message").assertIsDisplayed()
    }
  }

  @Test
  fun modelAloneOpensItsChoicesAndIsNotSent() {
    chat("done") {
      compose.onNodeWithTag("message").performTextInput("/model")
      compose.onNodeWithTag("send").performClick()
      shows("For hard problems")
      compose.onNodeWithText("/model").assertDoesNotExist()
    }
  }

  @Test
  fun aRotationKeepsWhatIsOpen() {
    open("chat", "chat" to "done").use { scenario ->
      shows("Ran 3 commands")
      compose.onNodeWithText("Ran 3 commands").performClick()
      compose.onNode(ofTheList("cargo test")).performClick()
      shows("running 4 tests", substring = true)
      scenario.recreate()
      shows("running 4 tests", substring = true)
    }
  }

  @Test
  fun onlyAChatWithoutAMessageGreets() {
    open("chat", "chat" to "empty").use { shows("How can I help you?") }
    chat("done") { compose.onNodeWithText("How can I help you?").assertDoesNotExist() }
  }

  /** ADR 0119: what the Agent expects next is written by a tap, without the keyboard. */
  @Test
  fun aSuggestionIsWrittenByATapAndSent() {
    chat("done") {
      compose.onNodeWithTag("message").assertContentDescriptionEquals("Message")
      compose.onNodeWithTag("suggestion").performClick()
      compose.onNodeWithTag("suggestion").assertDoesNotExist()
      compose
        .onNodeWithTag("message")
        .assertTextEquals("Commit this and open a pull request")
        .assertIsNotFocused()
      compose.onNodeWithTag("send").performClick()
      shows("nothing was sent", substring = true)
      compose.onNodeWithTag("suggestion").assertDoesNotExist()
    }
  }

  @Test
  fun aRequestFoldedIsALineToOpenAgain() {
    chat("asks") {
      compose.onNodeWithContentDescription("Answer later").performClick()
      compose.onNodeWithTag("message").performTextInput("Not yet")
      compose.onNodeWithTag("request bar").performClick()
      compose.onNodeWithTag("allow").assertIsDisplayed()
      compose.onNodeWithContentDescription("Answer later").performClick()
      shows("Not yet")
    }
  }

  @Test
  fun aMessageSentIsShownAndTheFieldEmptied() {
    chat("done") {
      compose.onNodeWithTag("message").performTextInput("And the docs")
      compose.onNodeWithTag("send").performClick()
      shows("This is sample data, so nothing was sent.", substring = true)
      compose.onNodeWithTag("message").assertTextEquals("")
    }
  }

  /** Copy and Select text are offered for a message and for an answer. */
  @Test
  fun aLongPressOffersTheText() {
    chat("done") {
      compose
        .onNodeWithText("All tests and clippy pass. I did not run it on Windows.")
        .performTouchInput { longClick() }
      shows("Copy")
      compose.onNodeWithText("Select text").performClick()
      compose.onNodeWithTag("whole text").assertIsDisplayed()
    }
  }

  @Test
  fun aMessageIsEditedUntilThatIsLeft() {
    chat("editing") {
      shows("Edit message · File changes stay")
      compose.onNodeWithTag("message").assertTextEquals(LAST_MESSAGE)
      compose.onNodeWithContentDescription("Cancel").performClick()
      compose.onNodeWithTag("editing").assertDoesNotExist()
      compose.onNodeWithTag("suggestion").assertIsDisplayed()
      compose.onNodeWithText("All tests and clippy pass", substring = true).assertIsDisplayed()
    }
  }

  /** What the Agent asks makes room, and is gone with what the edit lets go of. */
  @Test
  fun aMessageIsEditedInPlaceOfWhatTheAgentAsks() {
    chat("asks") {
      fun edit() {
        compose.onNodeWithText(LAST_MESSAGE).performTouchInput { longClick() }
        ofTheMenu("Edit").performClick()
        compose.onNodeWithTag("message").assertIsFocused().assertTextEquals(LAST_MESSAGE)
        compose.onNodeWithTag("request").assertDoesNotExist()
        compose.onNodeWithTag("request bar").assertDoesNotExist()
      }
      edit()
      compose.onNodeWithContentDescription("Cancel").performClick()
      compose.onNodeWithTag("request").assertIsDisplayed()
      edit()
      compose.onNodeWithTag("message").performTextReplacement("Do the second")
      compose.onNodeWithContentDescription("Send").performClick()
      shows("What the agent left running will end: vite.")
      compose.onNodeWithTag("message").assertTextEquals("Do the second")
      compose.onNodeWithText("Send").performClick()
      shows("This is sample data", substring = true)
      compose.onNodeWithText("Do the second").assertIsDisplayed()
      compose.onNodeWithText(LAST_MESSAGE).assertDoesNotExist()
      compose.onNodeWithTag("request").assertDoesNotExist()
      compose.onNodeWithTag("message").assertTextEquals("")
    }
  }

  @Test
  fun aMessageBeforeACompactionSaysWhyItCannotBeEdited() {
    chat("marks") {
      compose.onNodeWithTag("conversation").performScrollToNode(hasText(LAST_MESSAGE))
      compose.onNodeWithText(LAST_MESSAGE).performTouchInput { longClick() }
      compose
        .onNodeWithText("The conversation was compacted after this message. Fork it instead.")
        .assertIsNotEnabled()
    }
  }

  /** The demo computer refuses it. */
  @Test
  fun anAnswerForks() {
    chat("done") {
      compose.onNodeWithText("All tests and clippy pass", substring = true).performTouchInput {
        longClick()
      }
      ofTheMenu("Edit").assertDoesNotExist()
      compose.onNodeWithText("Fork from here").performClick()
      shows("Pair a computer first.")
      compose.onNodeWithText("Fork from here").assertDoesNotExist()
    }
  }

  /** What a long press offers; a step may be called the same. */
  private fun ofTheMenu(item: String) = compose.onNode(hasText(item) and hasAnyAncestor(isPopup()))

  /** A step in the drawer, whose row in the conversation is behind it. */
  private fun ofTheList(step: String) =
    hasText(step, substring = true) and hasAnyAncestor(hasTestTag("steps"))

  @Test
  fun whatATurnDidStaysAndOpensFromItsRow() {
    chat("done") {
      shows("3m 12s · ", substring = true)
      compose.onNodeWithText("Ran 3 commands").performClick()
      compose.onNode(ofTheList("cargo test")).performClick()
      shows("running 4 tests", substring = true)
    }
  }

  @Test
  fun theToDosOpenFromTheirTag() {
    chat("working") {
      compose.onNodeWithTag("running").assertIsDisplayed()
      compose.onNodeWithTag("now").performClick()
      shows("Do the same in the Diff Pane")
    }
  }

  /** What was asked, and why it was refused. */
  @Test
  fun anAnsweredRequestIsReadAgain() {
    chat("done") {
      compose
        .onNodeWithTag("conversation")
        .performScrollToNode(hasText("git push", substring = true))
      compose.onNodeWithText("git push", substring = true).performClick()
      shows("Push the branch")
      shows("Not before the tests pass on Linux.")
    }
  }

  @Test
  fun aChatThatCannotStartSaysWhyOnTheWholePage() {
    open("chat", "chat" to "trust").use {
      shows("Trust this folder?", substring = true)
      compose.onNodeWithTag("message").assertDoesNotExist()
    }
  }

  @Test
  fun aChatWhoseComputerIsOutOfReachOffersToTryAgain() =
    chat("unreached") {
      shows("Can't reach macmini")
      compose.onNodeWithText("Try again").assertIsDisplayed()
    }

  @Test
  fun aNewChatAndPastConversationsAreInTheWorkspacesMenu() {
    open("device").use {
      compose.onNodeWithContentDescription("condr actions").performClick()
      shows("New chat")
      compose.onNodeWithText("Past conversations").performClick()
      shows("Release notes for 0.3.6")
      compose.onNodeWithText("Update the interface library").performClick()
      shows("Continue in", substring = true)
    }
  }

  @Test
  fun aRowShowsALineOfImagesAndEachOpensWithThoseBesideIt() {
    open("chat", "chat" to "images").use {
      shows("no longer flickers", substring = true)
      val conversation = compose.onNodeWithTag("conversation")
      conversation.performScrollToNode(hasContentDescription("And 2 more"))
      compose.onNodeWithContentDescription("light.png").assertDoesNotExist()
      compose.onNodeWithContentDescription("And 2 more").performClick()
      compose.onNodeWithContentDescription("light.png").assertExists()
      conversation.performScrollToNode(hasContentDescription("Show less"))
      compose.onNodeWithContentDescription("Show less").performClick()
      compose.onNodeWithContentDescription("light.png").assertDoesNotExist()

      conversation.performScrollToNode(hasContentDescription("before.png"))
      compose.onNodeWithContentDescription("before.png").performClick()
      shows("1 / 5")
      compose.onNodeWithTag("images").performTouchInput { swipeLeft() }
      shows("2 / 5")
      shows("after.png")
      // Brought near, a swipe moves it instead of leaving it.
      compose.onNodeWithTag("images").performTouchInput { doubleClick() }
      compose.waitForIdle()
      compose.onNodeWithTag("images").performTouchInput { swipeLeft() }
      shows("2 / 5")
      compose.onNodeWithTag("images").performTouchInput { doubleClick() }
      compose.waitForIdle()
      compose.onNodeWithTag("images").performTouchInput { swipeLeft() }
      shows("3 / 5")
      compose.onNodeWithTag("images").performTouchInput { swipeLeft() }
      shows("4 / 5")
      shows("it was removed", substring = true)
      compose
        .onNode(hasContentDescription("Back") and hasAnyAncestor(hasTestTag("images")))
        .performClick()
      compose.onNodeWithTag("images").assertDoesNotExist()
    }
  }
}
