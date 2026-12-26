package dev.condr.companion

import android.content.Context
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.createFontFamilyResolver
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.test.core.app.ApplicationProvider
import dev.condr.companion.model.Conversation
import dev.condr.companion.ui.chat.AnswerEnd
import dev.condr.companion.ui.chat.LINK
import dev.condr.companion.ui.chat.Layouts
import dev.condr.companion.ui.chat.Paper
import dev.condr.companion.ui.chat.Piece
import dev.condr.companion.ui.chat.RowLine
import dev.condr.companion.ui.chat.lines
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatBlockContent
import uniffi.condr_mobile.ChatColumn
import uniffi.condr_mobile.ChatEditing
import uniffi.condr_mobile.ChatMarker
import uniffi.condr_mobile.ChatOrigin
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatSender
import uniffi.condr_mobile.ChatSenderKind
import uniffi.condr_mobile.RichText
import uniffi.condr_mobile.TextSpan
import uniffi.condr_mobile.TextStyle
import uniffi.condr_mobile.TurnOutcome

/** The conversation laid out off the main thread, and what a piece of new text costs (ADR 0115). */
class ChatLayoutTest {
  private val context = ApplicationProvider.getApplicationContext<Context>()

  private fun layouts(width: Int = 1_080, scale: Float = 1f) =
    Layouts(
      Paper(
        width,
        Density(2.625f, scale),
        LayoutDirection.Ltr,
        createFontFamilyResolver(context),
        LocaleList.current,
        Color.Black,
        Color.Gray,
        Color.Blue,
        Color.LightGray,
      ),
    )

  private fun rich(text: String) = RichText(text, emptyList())

  private fun block(content: ChatBlockContent, id: UInt = 0u) =
    ChatBlock(id, emptyList(), null, content)

  private fun answer(id: String, vararg blocks: ChatBlock, running: Boolean = false) =
    ChatRow(id, ChatRowContent.Answer(blocks.toList(), running, null, false))

  private val words = "The old content stays until the new one is here. ".repeat(200)

  /** The most measurements one step of `steps` took. */
  private fun most(layouts: Layouts, steps: List<ChatBlock>): Int = steps.maxOf { block ->
    val before = layouts.measured
    layouts.pieces("a", listOf(block))
    layouts.measured - before
  }

  private fun growing(text: String, step: Int, content: (String) -> ChatBlockContent) =
    (step..text.length step step).map { block(content(text.take(it))) }

  @Test
  fun newTextCostsTheSameHoweverLongTheAnswerIs() {
    val paragraph = growing(words, 64) { ChatBlockContent.Paragraph(rich(it)) }
    assertTrue(most(layouts(), paragraph) <= 3)

    val source = (1..400).joinToString("\n") { "let line_$it = $it;" }
    val code = growing(source, 64) { ChatBlockContent.Code("rust", it) }
    assertTrue(most(layouts(), code) <= 3)

    val header = listOf(rich("Name"), rich("What"))
    val rows = (1..100).map { listOf(rich("row $it"), rich("what $it is")) }
    val table =
      rows.indices.map {
        block(
          ChatBlockContent.Table(
            listOf(ChatColumn.LEADING, ChatColumn.LEADING),
            header,
            rows.take(it + 1),
          ),
        )
      }
    val layouts = layouts()
    layouts.pieces("a", listOf(table.first()))
    assertEquals(2, most(layouts, table.drop(1)))
  }

  @Test
  fun aBlockThatDidNotChangeIsNotMeasuredAgain() {
    val layouts = layouts()
    val first = block(ChatBlockContent.Paragraph(rich(words)))
    val before = layouts.pieces("a", listOf(first))
    val measured = layouts.measured
    val after =
      layouts.pieces("a", listOf(first, block(ChatBlockContent.Paragraph(rich("New.")), 1u)))
    assertEquals(measured + 1, layouts.measured)
    before.forEachIndexed { index, piece -> assertSame(piece, after[index]) }
  }

  @Test
  fun aLongTextIsRowsOfAFewLinesThatHoldAllOfIt() {
    val pieces =
      layouts().pieces("a", listOf(block(ChatBlockContent.Paragraph(rich(words))))).map {
        it as Piece.Text
      }
    assertTrue(pieces.size > 5)
    assertTrue(pieces.all { it.laid.lineCount <= 16 })
    assertEquals(words, pieces.joinToString("") { it.text.text })
    assertEquals(pieces.size, pieces.map { it.key }.toSet().size)
    // Only the first keeps its distance from what comes before.
    assertTrue(pieces.drop(1).all { it.above == 0 })
  }

  @Test
  fun aLargerTextSizeOrANarrowerPageTakesMoreRoom() {
    val blocks = listOf(block(ChatBlockContent.Paragraph(rich(words))))
    fun height(layouts: Layouts) = layouts.pieces("a", blocks).sumOf { it.height }
    val height = height(layouts())
    assertTrue(height(layouts(scale = 1.5f)) > height)
    assertTrue(height(layouts(width = 600)) > height)
  }

  @Test
  fun onlyAnAddressOnTheWebOpens() {
    val text =
      RichText(
        "site file",
        listOf(
          TextSpan(0u, 4u, TextStyle.Link("https://condr.dev")),
          TextSpan(5u, 9u, TextStyle.Link("src/main.rs:12")),
        ),
      )
    val piece =
      layouts().pieces("a", listOf(block(ChatBlockContent.Paragraph(text)))).single() as Piece.Text
    val links = piece.text.getStringAnnotations(LINK, 0, piece.text.length)
    assertEquals(listOf("https://condr.dev"), links.map { it.item })
  }

  private fun shown(vararg rows: ChatRow): List<String> =
    lines(Conversation(rows.toList()), layouts()).map { line ->
      when (line) {
        is AnswerEnd -> "end of ${line.row}"
        is RowLine -> line.row.id
        is Piece -> "text of ${line.row}"
        else -> line.key
      }
    }

  private fun message(id: String) =
    ChatRow(
      id,
      ChatRowContent.Message(
        null,
        listOf(ChatPart.Text("hi")),
        null,
        null,
        false,
        false,
        false,
        ChatEditing.NO,
      ),
    )

  @Test
  fun whatAnAnswerEndsWithStandsUnderItsChangedFiles() {
    val text = block(ChatBlockContent.Paragraph(rich("Done.")))
    val files = ChatRow("f1", ChatRowContent.Files("t1", emptyList(), 0u, 0u))
    assertEquals(
      listOf("m1", "text of a1", "f1", "end of a1", "m2", "text of a2"),
      shown(
        message("m1"),
        answer("a1", text),
        files,
        message("m2"),
        answer("a2", text, running = true),
      ),
    )
  }

  /** A marker names who interrupted; the outcome alone says that the Turn was. */
  @Test
  fun anInterruptIsSaidOnce() {
    val marker =
      ChatRow(
        "k1",
        ChatRowContent.Marker(
          ChatMarker.INTERRUPTED,
          "",
          ChatSender(ChatSenderKind.USER, null, ChatOrigin.CLI),
        ),
      )
    val outcome =
      ChatRow("o1", ChatRowContent.Outcome(TurnOutcome.INTERRUPTED, null, false, goesOn = false))
    assertEquals(listOf("m1", "k1"), shown(message("m1"), marker, outcome))
    assertEquals(listOf("m1", "o1"), shown(message("m1"), outcome))
  }
}
