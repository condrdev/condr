package dev.condr.companion

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.unit.dp
import dev.condr.companion.demo.DemoGroup
import dev.condr.companion.demo.DemoWorld
import org.junit.Test

private const val LAST = "The cases are written. All 3 fail for now."

/** The sample group chat (ADR 0120), as the iOS app's UI tests go about it. */
class GroupScenesTest : SceneTest() {
  private fun group(state: String, test: () -> Unit) =
    open("group", "group" to state).use {
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("goes to").fetchSemanticsNodes().isNotEmpty() ||
          compose.onAllNodesWithTag("request").fetchSemanticsNodes().isNotEmpty()
      }
      test()
    }

  private fun goesTo(names: String) =
    compose.waitUntil(5_000) {
      compose
        .onAllNodes(hasTestTag("goes to") and hasContentDescription("To $names"))
        .fetchSemanticsNodes()
        .isNotEmpty()
    }

  /** One among the Members in their sheet, or in the list after an `@`. */
  private fun among(tag: String, name: String) =
    compose.onNode(hasText(name) and hasAnyAncestor(hasTestTag(tag)))

  @Test
  fun whoWorksIsSaidAndOpensTheMembers() {
    group("working") {
      compose.onNode(hasTestTag("at work") and hasText("dev, test")).performClick()
      shows("Editing auth/session.rs", substring = true)
      shows("Running cargo test", substring = true)
      compose.onNodeWithText("Stop all").performClick()
      shows("You stopped every Member")
      shows("Idle")
      compose.onNodeWithTag("at work").assertDoesNotExist()
    }
  }

  /** Two Members ask at once: each is answered in the composer's place, in any order. */
  @Test
  fun whatTheMembersAskIsAnsweredInTheGroup() {
    group("request") {
      shows("dev · Allow this command?")
      shows("1/2")
      compose.onNodeWithTag("message").assertDoesNotExist()
      compose.onNodeWithContentDescription("Next").performClick()
      shows("test · Allow this command?")
      tap("allow")
      shows("You allowed test: docker compose up -d database")
      shows("dev · Allow this command?")
      compose.onNodeWithText("1/2").assertDoesNotExist()
      compose.onNodeWithContentDescription("Answer later").performClick()
      compose.onNodeWithTag("message").assertIsDisplayed()
      compose.onNodeWithTag("request bar").performClick()
      tap("allow")
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("request").fetchSemanticsNodes().isEmpty()
      }
      shows("dev, test")
    }
  }

  @Test
  fun aMembersFolderIsTrustedFromTheGroup() {
    group("trust") {
      shows("dev · Trust this folder?")
      tap("trust")
      compose.waitUntil(5_000) {
        compose.onAllNodesWithTag("request").fetchSemanticsNodes().isEmpty()
      }
      compose.onNodeWithTag("message").assertIsDisplayed()
    }
  }

  /** The pill writes an `@`, and what is chosen after it says whom the message goes to. */
  @Test
  fun aMessageGoesToWhomeverIsNamed() {
    group("done") {
      goesTo("lead")
      compose.onNodeWithTag("goes to").performClick()
      compose.onNodeWithTag("message").assertIsFocused().assertTextEquals("@")
      among("completions", "review").performClick()
      compose.onNodeWithTag("message").assertTextEquals("@review ")
      goesTo("review")
      compose.onNodeWithTag("message").performTextInput("@al")
      among("completions", "all").performClick()
      goesTo("all")
      compose.onNodeWithTag("message").performTextInput("stop here")
      compose.onNodeWithTag("send").performClick()
      shows("@review @all stop here")
      compose.onNodeWithTag("message").assertTextEquals("Say something", "")
      goesTo("lead")
    }
  }

  @Test
  fun aReplyGoesToWhoeverSaidIt() {
    group("working") {
      compose.onNodeWithText(LAST).performTouchInput { longClick() }
      ofTheMenu("Copy").assertIsDisplayed()
      ofTheMenu("Select text").assertIsDisplayed()
      ofTheMenu("Reply").performClick()
      shows("test: $LAST")
      goesTo("test")
      compose.onNodeWithContentDescription("Cancel reply").performClick()
      compose.onNodeWithTag("replying").assertDoesNotExist()
      goesTo("lead")
      compose.onNodeWithText(LAST).performTouchInput { longClick() }
      ofTheMenu("Reply").performClick()
      compose.onNodeWithTag("message").performTextInput("Good")
      compose.onNodeWithTag("send").performClick()
      shows("Reply to test")
      compose.onNodeWithTag("replying").assertDoesNotExist()
    }
  }

  /** The composer comes back for it from under what is asked. */
  @Test
  fun aReplyIsWrittenWhileAMemberAsks() {
    group("request") {
      compose.onNodeWithText(LAST).performTouchInput { longClick() }
      ofTheMenu("Reply").performClick()
      shows("test: $LAST")
      compose.onNodeWithTag("message").assertIsFocused()
      compose.onNodeWithTag("request bar").assertIsDisplayed()
    }
  }

  @Test
  fun aPausedGroupGoesOn() {
    group("paused") {
      shows("Paused: the Members woke each other 50 times")
      compose.onNodeWithText("Continue").performClick()
      shows("Idle")
      compose.onNodeWithText("Continue").assertDoesNotExist()
    }
  }

  @Test
  fun aMessageThatWaitsIsTakenBack() {
    group("queued") {
      shows("for dev")
      // Whom the person waits for, and nobody else.
      compose.onNodeWithTag("at work").assertDoesNotExist()
      compose.onNode(hasTestTag("awaited") and hasText("Editing auth/session.rs")).performClick()
      shows("Codex · Full-stack team")
      compose.onNodeWithContentDescription("Back").performClick()
      compose.onNodeWithContentDescription("Take back").performClick()
      compose.onNodeWithTag("queue").assertDoesNotExist()
      compose.onNodeWithTag("message").assertTextEquals("Put it in the changelog too")
    }
  }

  @Test
  fun aMemberThatFailedGoesOn() {
    group("failed") {
      shows("dev · Failed")
      shows("API Error: 529 Overloaded")
      compose.onNodeWithText("Retry").performClick()
      compose.waitUntil(5_000) {
        compose
          .onAllNodes(hasTestTag("at work") and hasText("dev"))
          .fetchSemanticsNodes()
          .isNotEmpty()
      }
      compose.onNodeWithText("Retry").assertDoesNotExist()
    }
  }

  /** What is in its way is not in the page of a Member: closing it, or its Agent's other forms. */
  @Test
  fun aMemberNamedOrSpeakingOpensItsPage() {
    group("done") {
      compose.onNodeWithText("2 files changed").performClick()
      shows("Codex · Full-stack team")
      compose.onNodeWithContentDescription("More").assertDoesNotExist()
      shows("To dev")
      compose.onNodeWithContentDescription("Back").performClick()
      compose.onNodeWithText("@review changed, have a look.").performTouchInput {
        click(centerLeft.copy(x = 32.dp.toPx()))
      }
      shows("From lead · group chat")
      shows("To review")
      // Its own page knows the others as well.
      compose.onNode(hasText("@test write a case", substring = true)).performFirstLinkClick {
        (it.item as LinkAnnotation.Url).url.endsWith("test")
      }
      shows("To test")
      compose.onNodeWithContentDescription("Back").performClick()
      shows("To review")
      compose.onNodeWithContentDescription("Back").performClick()
      compose.onNodeWithText("@dev commit it, please").performFirstLinkClick()
      shows("To dev")
    }
  }

  @Test
  fun membersAreAddedByTheirRoleAndRemoved() {
    group("working") {
      compose.onNodeWithTag("group title").performClick()
      among("members", "Leader").assertIsDisplayed()
      compose.onNodeWithContentDescription("More, lead").assertDoesNotExist()
      among("members", "Add Member").performClick()
      ofTheMenu("test").performClick()
      shows("test-2")
      compose.onNodeWithContentDescription("More, test-2").performClick()
      compose.onNodeWithText("Remove from group chat").performClick()
      shows("Remove test-2?")
      compose.onNodeWithText("Remove").performClick()
      compose.waitUntil(5_000) {
        compose.onAllNodes(hasContentDescription("More, test-2")).fetchSemanticsNodes().isEmpty()
      }
    }
  }

  @Test
  fun aGroupNobodyWroteToShowsWhoIsInItAndClosingAsks() {
    group("empty") {
      compose.onNodeWithTag("crew").assertIsDisplayed()
      compose.onNodeWithContentDescription("More").performClick()
      compose.onNodeWithText("Close group chat").performClick()
      // A Member may be at work for what was written to it alone.
      shows("Each Member’s own conversation stays.", substring = true)
    }
    group("working") {
      compose.onNodeWithContentDescription("More").performClick()
      compose.onNodeWithText("Close group chat").performClick()
      shows("dev, test are at work and will be interrupted.", substring = true)
      compose.onNodeWithText("Cancel").performClick()
      compose.onNodeWithTag("conversation").assertIsDisplayed()
    }
  }

  @Test
  fun aGroupThatCannotBeShownAnyMoreKeepsWhatWasSaid() {
    group("ended") {
      shows("This group chat can no longer be shown")
      shows("The group chat is gone")
      shows(LAST)
      compose.onNodeWithTag("message").performTextInput("Still there?")
      compose.onNodeWithTag("send").assertIsNotEnabled()
    }
    group("updating") {
      shows("Updating…")
      compose.onNodeWithTag("message").performTextInput("Still there?")
      compose.onNodeWithTag("send").assertIsNotEnabled()
    }
    group("done") {
      compose.onNodeWithTag("message").performTextInput("Still there?")
      compose.onNodeWithTag("send").assertIsEnabled()
    }
  }

  @Test
  fun theListsNameATeamAndWhoWorksOrAsks() {
    open("group-device", "group" to "working").use {
      shows(DemoGroup.TEAM)
      shows("dev, test")
      // Its Members are not in the list.
      compose.onNodeWithText("review").assertDoesNotExist()
    }
    open("group-device", "group" to "paused").use { shows("Paused", substring = true) }
    open("agents", "group" to "request").use {
      shows(DemoGroup.TEAM)
      shows("dev · WANTS TO RUN")
    }
  }

  @Test
  fun aGroupChatBeginsInTheWorkspacesMenu() {
    open("device").use {
      compose.onNodeWithContentDescription("condr actions").performClick()
      compose.onNodeWithText("New group chat").performClick()
      shows(DemoGroup.TEAM)
      shows("4 Members")
      compose.onNodeWithText("Docs").performClick()
      // The demo computer refuses it.
      shows("Pair a computer first.")
    }
  }

  /** What stops elsewhere is told by the name of its Team. */
  @Test
  fun aBannerNamesTheTeamAndSaysThatItIsPaused() {
    open("settings", "group" to "queued").use {
      shows("Text size")
      onApp {
        // Only what changes after the first look earns one.
        it.current()?.session?.refresh()
        it.current()?.client?.openGroup(DemoWorld.MACMINI, DemoGroup.PANE)?.stop()
      }
      shows("${DemoGroup.TEAM} needs you")
      shows("Paused · condr · macmini")
    }
  }
}
