package dev.condr.companion

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import dev.condr.companion.model.Attachment
import dev.condr.companion.model.Completing
import dev.condr.companion.model.Draft
import dev.condr.companion.model.DraftPart
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Preferences
import dev.condr.companion.model.Writing
import dev.condr.companion.model.completing
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.Json
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatPart

/** A message as it is written, kept, sent and given back (ADR 0115). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class ChatDraftTest {
  private val image = ChatPart.Image(ChatImage("i1", "image/jpeg", "a.jpg", 12u))
  private val app = DraftPart(DraftPart.Kind.FOLDER, "src/app")
  private val main = DraftPart(DraftPart.Kind.REFERENCE, "src/app/main.rs")

  @Before fun main() = Dispatchers.setMain(StandardTestDispatcher())

  @After fun reset() = Dispatchers.resetMain()

  private fun parts(text: String, vararg named: DraftPart) = Draft(text, named.toList()).parts()

  @Test
  fun aNameStandsForItsFileOnlyWhereItIsWhole() {
    assertEquals(
      listOf(
        ChatPart.Text("see "),
        ChatPart.Reference("src/app/main.rs", folder = false),
        ChatPart.Text(" in "),
        ChatPart.Reference("src/app", folder = true),
        ChatPart.Text("."),
      ),
      parts(" see @src/app/main.rs in @src/app. ", app, main),
    )
    assertEquals(
      listOf(ChatPart.Text("@src/apple @src/app.rs")),
      parts("@src/apple @src/app.rs", app),
    )
    assertEquals(listOf(ChatPart.Text("me@src/other")), parts("me@src/other", app))
  }

  @Test
  fun whatIsSentComesBackAsItWasWritten() {
    val sent = Draft("look at @src/app/main.rs please", listOf(main), listOf(DraftPart.of(image)))
    val parts = sent.parts()
    assertEquals(image, parts.first())
    assertEquals(sent, Draft.of(parts))
    val both = Draft("and more").with(parts)
    assertEquals("look at @src/app/main.rs please\nand more", both.text)
    assertEquals(sent.parts().dropLast(1), both.parts().dropLast(1))
  }

  @Test
  fun aDraftIsKeptInAFormThatReadsBack() {
    val draft = Draft("@src/app", listOf(app), listOf(DraftPart.of(image)))
    assertEquals(draft, Json.decodeFromString<Draft>(Json.encodeToString(draft)))
  }

  @Test
  fun everyPaneHasItsOwnDraftAndTheOldestMakeRoom() {
    val preferences = Preferences.inMemory()
    fun pane(number: Int) = PaneRef("desk", number.toULong())
    for (number in 1..51) preferences.keepDraft(pane(number), Draft("to $number"))
    assertEquals("to 51", preferences.draft(pane(51)).text)
    assertEquals("to 2", preferences.draft(pane(2)).text)
    assertTrue(preferences.draft(pane(1)).isEmpty)
    preferences.keepDraft(pane(2), Draft(" "))
    assertEquals(Draft(), preferences.draft(pane(2)))
  }

  @Test
  fun aSlashCompletesOnlyAtTheStartAndAnAtOnlyAtAWord() {
    assertEquals(Completing('/', 0 until 3, "mo"), completing("/mo", 3))
    assertNull(completing("/model x", 8))
    assertNull(completing("a /mo", 5))
    assertEquals(Completing('@', 4 until 7, "sr"), completing("see @sr", 7))
    assertEquals(Completing('@', 1 until 4, "sr"), completing("看@sr", 4))
    assertNull(completing("me@desk", 7))
    assertNull(completing("@src/app is", 11))
    // What stands behind the cursor is not asked for.
    assertEquals("s", completing("@src", 2)?.query)
  }

  /** Whom it goes to is chosen by writing an `@` where the cursor is (ADR 0120). */
  @Test
  fun anAtToChooseAMemberIsWrittenAsAWordAndNotTwice() {
    val writing = Writing(Draft()) {}
    fun after(text: String, cursor: Int = text.length): String {
      writing.type(TextFieldValue(text, TextRange(cursor)))
      writing.name()
      assertEquals('@', completing(writing.typed.text, writing.typed.selection.end)?.sign)
      return writing.typed.text
    }
    assertEquals("@", after(""))
    assertEquals("fix it @", after("fix it"))
    assertEquals("fix @it", after("fix it", cursor = 4))
    assertEquals("fix it @de", after("fix it @de"))
  }

  @Test
  fun aMemberNamedInAMessageTakenBackIsPartOfItsText() {
    val parts = listOf(ChatPart.Mention("@dev"), ChatPart.Text(" commit it"))
    assertEquals("@dev commit it", Draft.of(parts).text)
  }

  @Test
  fun aChosenFileReplacesWhatAskedForIt() {
    val writing = Writing(Draft()) {}
    writing.type(TextFieldValue("see @ma and go", TextRange(7)))
    writing.name(completing("see @ma and go", 7)!!, ChatFile("src/main.rs", folder = false))
    assertEquals("see @src/main.rs and go", writing.typed.text)
    assertEquals(TextRange(17), writing.typed.selection)
    assertEquals(ChatPart.Reference("src/main.rs", folder = false), writing.draft.parts()[1])
  }

  @Test
  fun onlyWhatIsOnTheDeviceIsKeptWithTheDraft() {
    val kept = ArrayList<Draft>()
    val writing = Writing(Draft("hello"), kept::add)
    val going = Attachment("a.jpg", Attachment.Source.Picture(ByteArray(3)))
    writing.attach(going)
    assertFalse(writing.isWhole)
    assertTrue(kept.last().attached.isEmpty())
    going.part = DraftPart.of(image)
    writing.attachedChanged()
    assertTrue(writing.isWhole)
    assertEquals(listOf(image, ChatPart.Text("hello")), kept.last().parts())
    val parts = kept.last().parts()
    assertEquals(parts, writing.take())
    assertTrue(writing.isEmpty)
    val message = writing.sends(parts, queues = false)
    assertEquals(parts, kept.last().parts())
    writing.sent(message)
    assertEquals(Draft(), kept.last())
  }

  @Test
  fun aMessageGivenBackLeavesWhatIsGoingUpInPlace() {
    val writing = Writing(Draft("more")) {}
    val going = Attachment("b.jpg", Attachment.Source.Picture(ByteArray(3)))
    writing.attach(going)
    writing.giveBack(listOf(image, ChatPart.Text("first")))
    assertEquals("first\nmore", writing.typed.text)
    assertEquals(listOf("a.jpg", "b.jpg"), writing.attached.map { it.name })
    assertTrue(going in writing.attached)
  }
}
