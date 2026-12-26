package dev.condr.companion

import dev.condr.companion.model.Attachment
import dev.condr.companion.model.Draft
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.PaneRef
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.MobileException

/** The Chat on screen against a library that only answers (ADR 0115). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class OpenChatTest {
  private val dispatcher = StandardTestDispatcher()
  private val library = FakeChat()
  private val reports = ArrayList<String>()
  private var kept = Draft()

  @Before fun main() = Dispatchers.setMain(dispatcher)

  @After fun reset() = Dispatchers.resetMain()

  private fun settle() = dispatcher.scheduler.runCurrent()

  private fun open(waiting: CoroutineDispatcher = dispatcher) =
    OpenChat(
      PaneRef("desk", 1u),
      library,
      Draft("hello"),
      { kept = it },
      reports::add,
      waiting,
      dispatcher,
    )

  private fun picture() = Attachment("a.jpg", Attachment.Source.Picture(ByteArray(3)))

  @Test
  fun aChangeTheLibraryTellsOfIsTaken() {
    val chat = open()
    settle()
    assertNull(chat.now)
    val row = answer("a1", paragraph(0u, "one"))
    library.says(NOTHING_NEW.copy(order = listOf("a1"), rows = listOf(row), now = now()))
    chat.changed()
    settle()
    assertEquals(listOf(row), chat.conversation.rows)
    assertEquals(false, chat.now?.updating)
  }

  @Test
  fun aMessageThatDidNotGoIsWrittenAgain() {
    val chat = open()
    chat.send(steer = false)
    assertTrue(chat.writing.isEmpty)
    settle()
    assertEquals(listOf(ChatPart.Text("hello")), library.sent.single())
    assertTrue(kept.isEmpty)

    chat.writing.set("again")
    library.refusal = MobileException.Connection("offline")
    chat.send(steer = true)
    chat.writing.set("meanwhile")
    settle()
    assertEquals("again\nmeanwhile", chat.writing.typed.text)
    assertEquals(listOf("offline"), reports)
  }

  /** The person leaves the page before the message is on its way, or before it fails. */
  @Test
  fun leavingThePageLosesNoMessage() {
    val chat = open()
    library.refusal = MobileException.Connection("offline")
    chat.send(steer = false)
    chat.leave()
    settle()
    assertTrue("send" in library.asked)
    assertEquals("hello", kept.text)
  }

  @Test
  fun aQueuedMessageTakenBackIsWrittenBeforeTheRest() {
    val chat = open()
    library.takenBack = listOf(ChatPart.Text("queued"))
    chat.takeBack("m1")
    settle()
    assertEquals("queued\nhello", chat.writing.typed.text)
  }

  @Test
  fun aRequestIsAnsweredOnce() {
    val chat = open()
    chat.answer("r1", ChatAnswer.Option("allow"))
    chat.answer("r1", ChatAnswer.Option("deny"))
    assertEquals(setOf("r1"), chat.answering)
    settle()
    assertEquals(listOf("answer r1"), library.asked)
    assertTrue(chat.answering.isEmpty())
  }

  /** Choosing a photo leaves the app, which ends its connections. */
  @Test
  fun aPhotoWaitsForTheChatToCatchUp() {
    val chat = open()
    library.says(NOTHING_NEW.copy(now = now(updating = true)))
    settle()
    val photo = picture()
    chat.attach(photo)
    settle()
    assertTrue(library.asked.isEmpty())
    library.says(NOTHING_NEW.copy(now = now()))
    chat.changed()
    settle()
    assertEquals(listOf("image"), library.asked)
    assertEquals("i1", photo.part?.id)
    assertEquals(1, kept.attached.size)
  }

  @Test
  fun aPhotoTheConnectionDroppedGoesUpAgainAndARefusedOneSaysWhy() {
    val chat = open()
    library.says(NOTHING_NEW.copy(now = now()))
    settle()
    val photo = picture()
    library.refusal = MobileException.Refused("too large")
    chat.attach(photo)
    settle()
    assertEquals("too large", photo.problem)

    library.refusal = null
    chat.attachAgain(photo)
    settle()
    assertNull(photo.problem)
    assertEquals("i1", photo.part?.id)
  }

  @Test
  fun thePageBeforeIsAskedForOnceAtATime() {
    val chat = open()
    chat.loadEarlier()
    chat.loadEarlier()
    settle()
    assertEquals(listOf("earlier"), library.asked)
    chat.loadEarlier()
    settle()
    assertEquals(2, library.asked.size)
  }
}
