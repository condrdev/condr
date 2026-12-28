package dev.condr.companion

import dev.condr.companion.model.Conversation
import dev.condr.companion.ui.chat.countsText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.condr_mobile.ChatFoot
import uniffi.condr_mobile.ChatGrowth
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatStepCount
import uniffi.condr_mobile.ChatStepKind

/** What the library's changes make of the rows (ADR 0115). */
class ConversationTest {
  private val first = answer("a1", paragraph(0u, "one"), paragraph(1u, "two"))
  private val second = answer("a2", paragraph(0u, "three"), running = true)
  private val conversation =
    Conversation().after(NOTHING_NEW.copy(order = listOf("a1", "a2"), rows = listOf(second, first)))

  @Test
  fun rowsStandInTheLibrarysOrder() {
    assertEquals(listOf("a1", "a2"), conversation.rows.map { it.id })
  }

  @Test
  fun anAnswerThatGrewKeepsItsBlocksAndEveryOtherRow() {
    val grown =
      conversation.after(
        NOTHING_NEW.copy(
          grown =
            listOf(
              ChatGrowth(
                "a2",
                1u,
                listOf(paragraph(1u, "four")),
                false,
                null,
                ChatFoot(6u, 7u, true),
              ),
            ),
        ),
      )
    assertSame(first, grown.rows[0])
    val content = grown.rows[1].content as ChatRowContent.Answer
    assertEquals(2, content.blocks.size)
    assertSame((second.content as ChatRowContent.Answer).blocks[0], content.blocks[0])
    assertEquals(false to true, content.running to content.foot?.forks)
  }

  @Test
  fun anEarlierPageGoesFirstAndWhatLeftIsGone() {
    val earlier = answer("a0", paragraph(0u, "zero"))
    val after =
      conversation.after(NOTHING_NEW.copy(order = listOf("a0", "a2"), rows = listOf(earlier)))
    assertEquals(listOf("a0", "a2"), after.rows.map { it.id })
    assertSame(second, after.rows[1])
  }

  @Test
  fun nothingNewIsTheSameConversation() {
    assertSame(conversation, conversation.after(NOTHING_NEW.copy(now = now())))
  }

  @Test
  fun aRowTellsHowOftenEachSortOfStepWasTaken() {
    val counts =
      listOf(
        ChatStepCount(ChatStepKind.RUN, "", 1u),
        ChatStepCount(ChatStepKind.READ, "", 2u),
        ChatStepCount(ChatStepKind.TOOL, "navigate", 3u),
      )
    assertEquals(
      "Ran 1 command · Read 2 files · Called navigate 3 times",
      countsText(counts, atWork = false),
    )
    assertEquals(
      "Running 1 command · Reading 2 files · Calling navigate",
      countsText(counts, atWork = true),
    )
  }
}
