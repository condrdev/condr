package dev.condr.companion

import dev.condr.companion.model.Attachment
import dev.condr.companion.model.Draft
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Writing
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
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
import uniffi.condr_mobile.ChatRequest
import uniffi.condr_mobile.ChatRequestContent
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

  private val writing by lazy { Writing(Draft("hello")) { kept = it } }

  private fun open(waiting: CoroutineDispatcher = dispatcher) =
    OpenChat(PaneRef("desk", 1u), library, writing, reports::add, waiting, dispatcher)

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

  /** The app may end at any time, and what is kept is all that is left then. */
  @Test
  fun aMessageOnItsWayIsKeptAndShown() {
    val chat = open()
    chat.send(steer = false)
    chat.writing.set("next")
    assertEquals("hello\nnext", kept.text)
    assertEquals(listOf(ChatPart.Text("hello")), writing.sending.single().parts)
    settle()
    assertEquals("next", kept.text)
    // It is there, and shown until the conversation has it.
    assertEquals(1, writing.sending.size)
    library.says(NOTHING_NEW.copy(order = listOf("m1"), rows = listOf(answer("m1"))))
    chat.changed()
    settle()
    assertTrue(writing.sending.isEmpty())
  }

  @Test
  fun aMessageTheConversationHasBeforeTheAnswerIsNotShownTwice() {
    val waiting = StandardTestDispatcher(TestCoroutineScheduler())
    val chat = open(waiting)
    chat.send(steer = false)
    library.says(NOTHING_NEW.copy(order = listOf("m1"), rows = listOf(answer("m1"))))
    chat.changed()
    settle()
    assertEquals(1, chat.conversation.rows.size)
    waiting.scheduler.runCurrent()
    settle()
    assertTrue(writing.sending.isEmpty())
  }

  /** The person leaves the page before the message is on its way, or before it fails. */
  @Test
  fun aMessageThatFailsOnceThePageWasOpenedAgainIsWrittenThere() {
    library.refusal = MobileException.Connection("offline")
    val left = open()
    left.send(steer = false)
    left.leave()
    val chat = open()
    settle()
    assertTrue("send" in library.asked)
    assertEquals("hello", chat.writing.typed.text)
    assertEquals("hello", kept.text)
    assertEquals(listOf("offline"), reports)
  }

  @Test
  fun whatHoldsTheAgentUpIsAskedFirst() {
    fun request(id: String, blocking: Boolean) =
      ChatRequest(id, ChatRequestContent.Unknown(id), blocking, whole = true)
    val chat = open()
    val asked = listOf(request("a", false), request("b", true), request("c", true))
    library.says(NOTHING_NEW.copy(requests = asked))
    settle()
    assertEquals(listOf("b", "c", "a"), chat.requests.map { it.id })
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
  fun leavingThePageLosesNoAttachment() {
    val chat = open()
    library.says(NOTHING_NEW.copy(now = now()))
    settle()
    chat.attach(picture())
    chat.leave()
    // One that was still being read as the page went.
    chat.attach(picture())
    settle()
    assertEquals(2, kept.attached.size)
  }

  @Test
  fun aPhotoTheConnectionDroppedGoesUpOnceThePhoneHasCaughtUp() {
    val chat = open()
    library.says(NOTHING_NEW.copy(now = now()))
    settle()
    val photo = picture()
    library.refusal = MobileException.Connection("dropped")
    library.says(NOTHING_NEW.copy(now = now(updating = true)))
    chat.attach(photo)
    settle()
    assertEquals(listOf("image"), library.asked)
    assertNull(photo.problem)

    library.refusal = null
    library.says(NOTHING_NEW.copy(now = now()))
    chat.changed()
    settle()
    assertEquals("i1", photo.part?.id)
  }

  /** The phone may have caught up before the failure is known; and nothing is tried for ever. */
  @Test
  fun aPhotoTheConnectionKeepsDroppingIsLeftToThePerson() {
    val chat = open()
    library.says(NOTHING_NEW.copy(now = now()))
    settle()
    val photo = picture()
    library.refusal = MobileException.Connection("dropped")
    chat.attach(photo)
    settle()
    assertEquals(List(3) { "image" }, library.asked)
    assertEquals("dropped", photo.problem)

    library.refusal = null
    chat.attachAgain(photo)
    settle()
    assertEquals("i1", photo.part?.id)
  }

  @Test
  fun aRefusedPhotoSaysWhy() {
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

  @Test
  fun aPageThatBroughtNothingToSeeCameAllTheSame() {
    val chat = open()
    chat.loadEarlier()
    settle()
    assertEquals(1, chat.earlierPages)
  }

  @Test
  fun aPageThatDidNotComeWaitsToBeAskedForAgain() {
    val chat = open()
    library.refusal = MobileException.Connection("offline")
    chat.loadEarlier()
    settle()
    assertEquals("offline", chat.earlierProblem)
    assertEquals(0, chat.earlierPages)
    assertTrue(reports.isEmpty())
    library.refusal = null
    chat.loadEarlier()
    settle()
    assertNull(chat.earlierProblem)
    assertEquals(1, chat.earlierPages)
  }
}
