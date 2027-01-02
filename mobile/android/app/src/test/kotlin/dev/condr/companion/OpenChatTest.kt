package dev.condr.companion

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import dev.condr.companion.model.Attachment
import dev.condr.companion.model.Draft
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Writing
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatQueued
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

  @Test
  fun aSteeredMessageIsShownAsWaitingOnlyWhereTheTurnTakesNone() {
    val chat = open()
    library.says(NOTHING_NEW.copy(now = now().copy(running = true)))
    settle()
    chat.send(steer = true)
    library.says(NOTHING_NEW.copy(now = now().copy(running = true, steers = true)))
    chat.changed()
    settle()
    chat.writing.set("again")
    chat.send(steer = true)
    assertEquals(listOf(true, false), writing.sending.map { it.queues })
  }

  /** ADR 0119: it is only written by taking it, and is there while nothing else is. */
  @Test
  fun whatTheAgentExpectsNextIsWrittenByTakingIt() {
    val chat = open()
    val next = listOf(ChatPart.Text("Review "), ChatPart.Reference("src/a.rs", false))
    library.says(NOTHING_NEW.copy(now = now().copy(suggestion = next)))
    settle()
    assertEquals("something is written", emptyList<ChatPart>(), chat.suggestion)
    chat.takeSuggestion()
    assertEquals("hello", writing.typed.text)
    writing.set("")
    assertEquals(next, chat.suggestion)
    writing.edit("m1", listOf(ChatPart.Text("")))
    assertEquals(emptyList<ChatPart>(), chat.suggestion)
    writing.leaveEdit()

    chat.takeSuggestion()
    assertEquals("Review @src/a.rs", writing.typed.text)
    assertEquals(emptyList<ChatPart>(), chat.suggestion)
    settle()
    assertTrue(library.sent.isEmpty())
    chat.send(steer = false)
    assertEquals("it is on its way", emptyList<ChatPart>(), chat.suggestion)
    settle()
    assertEquals(next, library.sent.single())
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
      ChatRequest(id, null, ChatRequestContent.Unknown(id), blocking, whole = true)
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
    chat.takeBack(queued(edits = null))
    settle()
    assertEquals("queued\nhello", chat.writing.typed.text)
  }

  // Editing and forking

  private fun queued(edits: String?) =
    ChatQueued("m1", emptyList(), cut = false, sender = null, command = false, edits)

  private fun edit(chat: OpenChat, row: String = "u1", text: String = "Fix it") =
    chat.writing.edit(row, listOf(ChatPart.Text(text)))

  @Test
  fun whatIsWrittenIsPutAsideForAMessageThatIsEditedAndComesBack() {
    val chat = open()
    val going = picture()
    writing.attach(going)
    writing.type(TextFieldValue("hello", TextRange(2)))
    writing.edit("u1", listOf(ChatPart.File("/a.txt"), ChatPart.Text("Fix it")))
    writing.set("Fix it all")
    assertEquals(listOf("a.txt"), writing.attached.map { it.name })
    // It is what the phone keeps, and it alone.
    assertEquals(Draft("hello"), kept)

    // Another message takes the first one's place, and nothing else's.
    edit(chat, "u2", "And that")
    assertEquals("u2" to "And that", writing.edit?.row to writing.typed.text)
    writing.leaveEdit()
    assertNull(writing.edit)
    assertEquals(TextFieldValue("hello", TextRange(2)), writing.typed)
    assertEquals(listOf(going), writing.attached.toList())
    assertEquals(Draft("hello"), kept)
    assertTrue(library.asked.isEmpty())
  }

  @Test
  fun anAttachmentThatWasPutAsideStillGoesUp() {
    val chat = open()
    val photo = picture()
    chat.attach(photo)
    edit(chat)
    library.says(NOTHING_NEW.copy(now = now()))
    chat.changed()
    settle()
    assertEquals("i1", photo.part?.id)
    assertEquals(listOf("i1"), kept.attached.map { it.id })
    writing.leaveEdit()
    assertTrue(writing.isWhole)
  }

  @Test
  fun anEditedMessageGoesToItsPlaceAndWhatWasPutAsideIsBackAtOnce() {
    val waiting = StandardTestDispatcher(TestCoroutineScheduler())
    val chat = open(waiting)
    edit(chat)
    writing.set("Fix it all")
    assertTrue(chat.goesBack)
    // It never steers.
    chat.send(steer = true)
    assertEquals("hello", writing.typed.text)
    assertNull(writing.edit)
    // The library shows it, and until it does the Agent asks nothing that matters.
    assertTrue(writing.sending.isEmpty())
    assertTrue(chat.goesBack)
    assertEquals(1, chat.sendings)
    settle()
    waiting.scheduler.runCurrent()
    library.says(
      NOTHING_NEW.copy(
        order = listOf("m1"),
        rows = listOf(message("m1", "Fix it", sending = true)),
      ),
    )
    settle()
    assertEquals(listOf("edit u1"), library.asked)
    assertEquals(listOf(ChatPart.Text("Fix it all")), library.sent.single())
    // From here the library holds back what the Agent asks.
    assertFalse(chat.goesBack)
    library.says(NOTHING_NEW.copy(order = listOf("u3"), rows = listOf(message("u3", "Fix it"))))
    chat.changed()
    settle()
    assertEquals(Draft("hello"), kept)
  }

  @Test
  fun whatWouldEndWithAnEditedMessageIsAskedAbout() {
    val chat = open()
    edit(chat)
    library.refusal = MobileException.OtherProcesses("pnpm dev")
    chat.send(steer = false)
    settle()
    assertEquals("u1" to "Fix it", writing.edit?.row to writing.typed.text)
    assertEquals("pnpm dev", writing.edit?.ends)
    assertTrue(reports.isEmpty())

    library.refusal = null
    chat.sendEdited(endOthers = true)
    assertEquals("hello", writing.typed.text)
    settle()
    assertEquals(listOf("edit u1", "edit u1 and end the others"), library.asked)
    assertNull(writing.edit)
  }

  @Test
  fun anEditedMessageWithNoPlaceAnyMoreIsWrittenBeforeTheRest() {
    val chat = open()
    edit(chat)
    library.refusal = MobileException.MessageGone("gone")
    chat.send(steer = false)
    settle()
    assertNull(writing.edit)
    assertEquals("Fix it\nhello", writing.typed.text)
    assertEquals("Fix it\nhello", kept.text)
    assertEquals(listOf("gone"), reports)
  }

  @Test
  fun anEditedMessageThatDidNotGoIsEditedAgain() {
    val chat = open()
    edit(chat)
    library.refusal = MobileException.Connection("offline")
    chat.send(steer = false)
    writing.set("hello again")
    settle()
    assertEquals("u1" to "Fix it", writing.edit?.row to writing.typed.text)
    assertNull(writing.edit?.ends)
    assertEquals(listOf("offline"), reports)
    writing.leaveEdit()
    assertEquals("hello again", writing.typed.text)
  }

  @Test
  fun anotherThatIsEditedByNowIsNotWrittenOver() {
    val chat = open()
    edit(chat)
    library.refusal = MobileException.Connection("offline")
    chat.send(steer = false)
    edit(chat, "u0", "Look")
    settle()
    assertEquals("u0" to "Look", writing.edit?.row to writing.typed.text)
    assertEquals("Fix it\nhello", kept.text)
  }

  /** Written into the edited one, it would be lost with that. */
  @Test
  fun aMessageGivenBackMeanwhileGoesToWhatWasPutAside() {
    val chat = open()
    library.refusal = MobileException.Connection("offline")
    chat.send(steer = false)
    writing.set("next")
    edit(chat)
    settle()
    assertEquals("Fix it", writing.typed.text)
    assertEquals("hello\nnext", kept.text)
    writing.leaveEdit()
    assertEquals("hello\nnext", writing.typed.text)
  }

  @Test
  fun aQueuedEditTakenBackIsEditedAgainInItsPlace() {
    val chat = open()
    library.takenBack = listOf(ChatPart.Text("queued"))
    chat.takeBack(queued(edits = "u1"))
    settle()
    assertEquals("u1" to "queued", writing.edit?.row to writing.typed.text)
    writing.leaveEdit()
    assertEquals("hello", writing.typed.text)
  }

  @Test
  fun aChatIsForkedOnceHoweverOftenItIsTapped() {
    val waiting = StandardTestDispatcher(TestCoroutineScheduler())
    val chat = open(waiting)
    val forked = ArrayList<PaneRef?>()
    fun fork() = CoroutineScope(dispatcher).launch { forked += chat.fork("a1") }
    fun answered() {
      settle()
      waiting.scheduler.runCurrent()
      settle()
    }
    fork()
    fork()
    answered()
    assertEquals(listOf("fork a1"), library.asked)
    assertEquals(listOf(null, PaneRef("desk", 7u)), forked)

    library.refusal = MobileException.Refused("too old")
    fork()
    answered()
    assertNull(forked.last())
    assertEquals(listOf("too old"), reports)
    assertFalse(chat.forking)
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
