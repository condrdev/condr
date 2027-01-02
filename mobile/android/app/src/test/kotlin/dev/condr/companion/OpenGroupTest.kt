package dev.condr.companion

import dev.condr.companion.model.Completing
import dev.condr.companion.model.Draft
import dev.condr.companion.model.OpenGroup
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Writing
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.ChatAnswer
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatProblem
import uniffi.condr_mobile.ChatRequest
import uniffi.condr_mobile.ChatRequestContent
import uniffi.condr_mobile.GroupGoes
import uniffi.condr_mobile.GroupQueued
import uniffi.condr_mobile.GroupTaken
import uniffi.condr_mobile.MobileException

/** The group chat on screen against a library that only answers (ADR 0120). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class OpenGroupTest {
  private val dispatcher = StandardTestDispatcher()
  private val library = FakeGroup()
  private val reports = ArrayList<String>()
  private var kept = Draft()
  private val writing by lazy { Writing(Draft("hello")) { kept = it } }

  @Before fun main() = Dispatchers.setMain(dispatcher)

  @After fun reset() = Dispatchers.resetMain()

  /** All the library says by now is taken. */
  private fun settle() {
    group.changed()
    dispatcher.scheduler.runCurrent()
  }

  private val group by lazy {
    OpenGroup(PaneRef("desk", 9u), library, writing, reports::add, dispatcher, dispatcher)
  }

  private val lead = member("lead", 1u)
  private val dev = member("dev", 2u)
  private val test = member("test", 3u)

  private fun request(id: String, at: ULong) =
    ChatRequest(id, at, ChatRequestContent.Unknown(id), blocking = true, whole = true)

  @Test
  fun whatWasSaidStandsInTheLibrarysOrderAndOnlyWhatChangedIsAnother() {
    library.says(
      groupNow(lead),
      order = listOf(1u, 2u),
      rows = listOf(said(2u, "dev"), said(1u, "lead")),
    )
    assertEquals(ChatEarlier.Loading, group.earlier)
    settle()
    val first = group.conversation.rows[0]
    assertEquals(listOf<ULong>(1u, 2u), group.conversation.rows.map { it.id })
    library.says(rows = listOf(said(2u, "dev", paragraph(0u, "more"))))
    settle()
    assertSame(first, group.conversation.rows[0])
    assertEquals(said(2u, "dev", paragraph(0u, "more")), group.conversation.rows[1])
    assertEquals(ChatEarlier.Nothing, group.earlier)
  }

  @Test
  fun aMessageKeepsWhatItRepliesToWhereItDidNotGo() {
    library.says(groupNow(lead, dev))
    settle()
    val answered = replied(4u)
    group.reply("4")
    settle()
    assertEquals(answered, writing.reply)
    group.send(listOf(dev), steer = true)
    assertNull(writing.reply)
    assertTrue(writing.isEmpty)
    settle()
    assertEquals("steer hello to 4", library.asked.last())

    writing.set("again")
    writing.reply = answered
    library.refusal = MobileException.Connection("offline")
    group.send(listOf(dev), steer = false)
    settle()
    assertEquals("send again to 4", library.asked.last())
    assertEquals("again", writing.typed.text)
    assertEquals(answered, writing.reply)
    assertEquals(listOf("offline"), reports)
  }

  @Test
  fun aMessageIsShownAsWaitingWhereNoneOfThoseItGoesToTakesIt() {
    val works = dev.copy(status = AgentStatus.WORKING)
    library.says(groupNow(lead, works))
    settle()
    fun queues(goes: GroupGoes, steer: Boolean): Boolean {
      writing.set("hello")
      group.send(group.recipients(goes), steer)
      return writing.sending.last().queues
    }
    assertTrue(queues(GroupGoes.To(listOf("dev")), steer = false))
    assertFalse(queues(GroupGoes.To(listOf("dev")), steer = true))
    assertFalse(queues(GroupGoes.Everyone, steer = false))
  }

  /** A folder may be called as a Member is, and then names nobody (ADR 0120). */
  @Test
  fun whatWasChosenLastIsWhatItsNameStandsFor() {
    val at = Completing('@', 0..3, "dev")
    fun asked(): String {
      CoroutineScope(dispatcher).launch { group.goes() }
      dispatcher.scheduler.runCurrent()
      return library.asked.last { it.startsWith("goes") }
    }
    writing.set("@dev")
    writing.name(at, ChatFile("dev", folder = true))
    assertEquals("goes ${listOf(ChatPart.Reference("dev", folder = true))} to null", asked())
    writing.name(at, "dev")
    assertEquals("goes ${listOf(ChatPart.Text("@dev"))} to null", asked())
  }

  @Test
  fun aQueuedMessageTakenBackIsWrittenBeforeTheRest() {
    library.takenBack = GroupTaken(listOf(ChatPart.Text("queued")), replied(4u))
    settle()
    group.takeBack(GroupQueued("q1", emptyList(), null, listOf("dev")))
    settle()
    assertEquals("take back q1", library.asked.last())
    assertEquals("queued\nhello", writing.typed.text)
    assertEquals(replied(4u), writing.reply)
  }

  /** A Member's Chat is open only while it waits for the person. */
  @Test
  fun whatTheMembersAskIsShownTheOldestFirst() {
    val blocked = listOf(dev, test).map { it.copy(status = AgentStatus.BLOCKED) }
    library.says(groupNow(lead, *blocked.toTypedArray()))
    val ofDev = FakeMemberChat().also { library.chats[2u] = it }
    val ofTest = FakeMemberChat().also { library.chats[3u] = it }
    ofDev.says(NOTHING_NEW.copy(now = now(), requests = listOf(request("b", 20u))))
    ofTest.says(NOTHING_NEW.copy(now = now(), requests = listOf(request("a", 10u))))
    settle()
    assertEquals(listOf("test" to "a", "dev" to "b"), asked())

    group.asked[0].let { it.chat.answer(it.request!!.id, ChatAnswer.Option("yes")) }
    settle()
    assertEquals(listOf("a"), ofTest.answered)
    ofTest.says(NOTHING_NEW.copy(requests = emptyList()))
    group.memberChanged(3u)
    settle()
    assertEquals(listOf("dev" to "b"), asked())

    library.says(groupNow(lead, blocked[0], test))
    settle()
    assertTrue(ofTest.left)
    assertFalse(ofDev.left)
    group.leave()
    assertTrue(ofDev.left)
  }

  private fun asked() = group.asked.map { it.member.name to it.request?.id }

  @Test
  fun whetherAFolderIsTrustedIsAskedBeforeAllElse() {
    library.says(
      groupNow(
        dev.copy(status = AgentStatus.BLOCKED),
        test.copy(status = AgentStatus.BLOCKED),
      ),
    )
    val trust =
      ChatPhase.Problem(
        ChatProblem.FOLDER_NOT_TRUSTED,
        message = "",
        needed = null,
        found = null,
        pane = null,
        fillsPage = true,
        canWrite = false,
      )
    library.chats[2u] =
      FakeMemberChat().apply {
        says(NOTHING_NEW.copy(now = now(), requests = listOf(request("a", 10u))))
      }
    library.chats[3u] =
      FakeMemberChat().apply { says(NOTHING_NEW.copy(now = now().copy(phase = trust))) }
    settle()
    assertEquals(listOf("test" to null, "dev" to "a"), asked())
  }
}
