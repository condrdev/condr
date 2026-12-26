package dev.condr.companion

import dev.condr.companion.ui.chat.Answers
import dev.condr.companion.ui.chat.LONGEST_PHOTO
import dev.condr.companion.ui.chat.RunsWith
import dev.condr.companion.ui.chat.atWork
import dev.condr.companion.ui.chat.fitted
import dev.condr.companion.ui.chat.halvings
import dev.condr.companion.ui.chat.inPieces
import dev.condr.companion.ui.chat.matching
import dev.condr.companion.ui.chat.opened
import dev.condr.companion.ui.chat.plainName
import dev.condr.companion.ui.chat.withoutEscapes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.condr_mobile.ChatCommand
import uniffi.condr_mobile.ChatOffer
import uniffi.condr_mobile.ChatOption
import uniffi.condr_mobile.ChatOptionMeaning
import uniffi.condr_mobile.ChatSubagent

/** What the Chat's page works out by itself (ADR 0115). */
class ChatPartsTest {
  @Test
  fun aPhotoGoesUpAtMostTwoThousandLong() {
    assertEquals(2_000 to 1_500, fitted(4_000, 3_000, LONGEST_PHOTO))
    assertEquals(1_125 to 2_000, fitted(2_268, 4_032, LONGEST_PHOTO))
    assertEquals(640 to 480, fitted(640, 480, LONGEST_PHOTO))
    assertEquals(2_000 to 1, fitted(100_000, 3, LONGEST_PHOTO))
  }

  @Test
  fun anImageIsDecodedNoSmallerThanItIsDrawn() {
    assertEquals(1, halvings(3_000, 1_600))
    assertEquals(2, halvings(3_200, 1_600))
    assertEquals(4, halvings(8_000, 1_600))
  }

  /** Another app gives it, and it becomes a file's name here and on the Device. */
  @Test
  fun aNameAnotherAppGaveIsOnlyAName() {
    assertEquals("passwd", plainName("../../etc/passwd"))
    assertEquals("b.txt", plainName("a\\b.txt"))
    assertEquals("ab", plainName("a\nb"))
    assertNull(plainName(".."))
    assertNull(plainName("/"))
  }

  @Test
  fun commandsThatBeginWithWhatIsWrittenComeFirst() {
    val commands =
      listOf("clear", "model", "review-me", "me").map { ChatCommand(it, null, null, false) }
    assertEquals(listOf("me", "review-me"), matching(commands, "ME").map { it.name })
    assertEquals(4, matching(commands, "").size)
  }

  @Test
  fun aLongOutputIsDrawnInPiecesThatHoldAllOfIt() {
    val text = (1..100).joinToString("\n") { "line $it" }
    val pieces = inPieces(text, lines = 40)
    assertEquals(3, pieces.size)
    assertEquals(text, pieces.joinToString("\n"))
    // Lines stay whole however long the text is.
    val wide = List(10) { "$it".repeat(1_500) }
    assertEquals(wide.chunked(2) { it.joinToString("\n") }, inPieces(wide.joinToString("\n")))
  }

  /** A command that waits for a permission must not seem to have a line end it does not have. */
  @Test
  fun aLineTooLongForAPieceIsCutBetweenWords() {
    val line = "word ".repeat(1_000).trim()
    val pieces = inPieces("first\n$line\nlast", most = 4_002)
    assertEquals("first\n$line\nlast", pieces[0] + "\n" + pieces.drop(1).joinToString(""))
    assertTrue(pieces.drop(1).dropLast(1).all { it.endsWith("word ") })
    val faces = "\uD83D\uDE00".repeat(3)
    assertEquals(listOf(2, 2, 2), inPieces(faces, most = 3).map { it.length })
  }

  @Test
  fun condrsOwnCommandsAloneOpenWhatTheyName() {
    val commands =
      listOf("model" to false, "model" to true, "effort" to true, "clear" to true).map {
        ChatCommand(it.first, null, null, fromCondr = it.second)
      }
    val offer = ChatOffer(emptyList(), emptyList(), commands, compacts = false)
    assertEquals(RunsWith.MODEL, opened("/model", offer))
    assertEquals(RunsWith.EFFORT, opened(" /effort ", offer))
    for (sent in listOf("/clear", "/model large", "model", "")) assertNull(opened(sent, offer))
    assertNull(opened("/model", offer.copy(commands = commands.take(1))))
  }

  @Test
  fun aTerminalsColoursAreNotText() {
    val escape = "\u001b"
    assertEquals(
      "ok done link",
      withoutEscapes(
        "$escape[1;32mok$escape[0m done $escape]8;;https://a.b\u0007link$escape]8;;$escape\\",
      ),
    )
  }

  @Test
  fun aSubagentThatOutlastsItsTurnCanBeInterrupted() {
    assertFalse(now().atWork)
    assertTrue(now().copy(subagents = listOf(ChatSubagent("step", "Look around"))).atWork)
  }

  @Test
  fun everyOptionIsOfferedAndTheVendorsOrderKept() {
    fun option(id: String, meaning: ChatOptionMeaning) = ChatOption(id, meaning, null, null)
    val always = option("always", ChatOptionMeaning.ALLOW_ALWAYS)
    val never = option("never", ChatOptionMeaning.DENY_ALWAYS)
    val again = option("again", ChatOptionMeaning.ALLOW_ONCE)
    val once = option("once", ChatOptionMeaning.ALLOW_ONCE)
    val no = option("no", ChatOptionMeaning.DENY_ONCE)
    val answers = Answers(listOf(always, once, never, no, again))
    assertEquals(once, answers.allow)
    assertEquals(no, answers.deny)
    assertEquals(listOf(always, never, again), answers.others)
  }
}
