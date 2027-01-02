package dev.condr.companion

import android.content.ContextWrapper
import dev.condr.companion.model.Alerts
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.Draft
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Preferences
import dev.condr.companion.model.Router
import dev.condr.companion.model.Session
import dev.condr.companion.model.calls
import dev.condr.companion.persistence.SavedDeviceStore
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatEnded
import uniffi.condr_mobile.DeviceStatus
import uniffi.condr_mobile.DeviceView
import uniffi.condr_mobile.Group
import uniffi.condr_mobile.GroupChanges
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NoHandle
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

/** What is on screen, a terminal or a Chat, against a library that only answers (ADR 0115). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class SessionTest {
  @get:Rule val folder = TemporaryFolder()

  private val dispatcher = StandardTestDispatcher()
  private val preferences = Preferences.inMemory()

  /** The Pane whose terminal the library was last told is on screen; none for a Chat. */
  private var watched: ULong? = null
  private var refusal: MobileException? = null
  private var duringHandover: () -> Unit = {}

  /** The Panes whose group chats the library was told are left. */
  private val left = ArrayList<ULong>()
  private val router = Router()

  private fun pane(id: ULong, title: String) =
    PaneView(
      id,
      title,
      AgentView("claude", "Claude", AgentStatus.IDLE, null),
      attention = false,
      exited = false,
    )

  private val workspace =
    WorkspaceView(
      1u,
      "condr",
      "~/condr",
      pinned = false,
      takesWorktrees = false,
      managedWorktree = false,
      listOf(pane(3u, "Crew").copy(group = true)),
      listOf(pane(4u, "dev").copy(chat = true, memberOf = 3u)),
    )

  private val client =
    object : FakeClient() {
      override fun showPane(
        address: String?,
        pane: ULong,
        rows: UShort,
        columns: UShort,
        cellWidth: UShort,
        cellHeight: UShort,
      ) {
        watched = pane.takeIf { address != null }
      }

      override fun openChat(address: String, pane: ULong): Chat {
        refusal?.let { throw it }
        return object : Chat(NoHandle) {
          override fun take(): ChatChanges = NOTHING_NEW

          override fun leave() {}
        }
      }

      override fun openGroup(address: String, pane: ULong): Group {
        refusal?.let { throw it }
        return object : Group(NoHandle) {
          override fun take(): GroupChanges = GroupChanges(null, emptyList(), null)

          override fun leave() {
            left += pane
          }
        }
      }

      override fun devices(): List<DeviceView> =
        listOf(DeviceView("desk", "desk", "desk", DeviceStatus.Connected, groups = true))

      override fun workspaces(address: String): List<WorkspaceView> = listOf(workspace)

      override fun handOver(
        address: String,
        pane: ULong,
        toChat: Boolean,
        endOthers: Boolean,
      ) {
        duringHandover()
        throw MobileException.Interrupted("dropped")
      }
    }

  private val session by lazy {
    val context =
      object : ContextWrapper(null) {
        override fun getCacheDir(): File = folder.root
      }
    val saved = SavedDeviceStore.ephemeral(context)
    Session(client, "", saved, Alerts(), router, context, preferences)
  }

  private val terminal = PaneRef("desk", 1u)
  private val chat = PaneRef("desk", 2u)
  private val group = PaneRef("desk", 3u)
  private val member = PaneRef("desk", 4u)

  @Before fun main() = Dispatchers.setMain(dispatcher)

  @After fun reset() = Dispatchers.resetMain()

  private fun showTerminal() = session.show(terminal, 40u, 50u, 8u, 16u)

  @Test
  fun aTerminalLeftForAChatIsReleased() {
    showTerminal()
    assertEquals(1uL, watched)
    session.showChat(chat)
    assertNull(watched)
    assertEquals(chat, session.shown)
  }

  @Test
  fun aChatThatIsStillOpenIsOnScreenAgain() {
    session.showChat(chat)
    val open = session.chat
    showTerminal()
    session.showChat(chat)
    assertSame(open, session.chat)
    assertEquals(chat, session.shown)
    assertNull(watched)
  }

  @Test
  fun whatIsWrittenIsTheSameEachTimeTheChatIsOpened() {
    session.showChat(chat)
    val writing = session.chat?.writing
    session.leaveChat(chat)
    session.showChat(chat)
    assertNotNull(writing)
    assertSame(writing, session.chat?.writing)
  }

  @Test
  fun aChatThatCannotBeOpenedSaysWhy() {
    refusal = MobileException.ChatsUnsupported("none")
    session.showChat(chat)
    assertEquals(ChatEnded.Unsupported, session.chatProblem)
    refusal = MobileException.Connection("offline")
    session.showChat(chat)
    assertEquals(ChatEnded.Failed("offline"), session.chatProblem)
    refusal = null
    session.showChat(chat)
    assertNull(session.chatProblem)
    assertNotNull(session.chat)
  }

  /** A Member's page stands over that of its group chat (ADR 0120). */
  @Test
  fun aGroupChatStaysOpenUnderTheChatOfItsMember() {
    router.path.add(DeviceRoute.Pane(group))
    session.showChat(group)
    val open = session.group
    assertNotNull(open)
    assertNull(session.chat)
    router.path.add(DeviceRoute.Pane(member))
    session.leaveChat(group)
    session.showChat(member)
    assertEquals(member, session.chat?.ref)
    assertSame(open, session.group)
    router.path.removeLastOrNull()
    session.leaveChat(member)
    session.showChat(group)
    assertSame(open, session.group)
    assertTrue(left.isEmpty())
    router.path.removeLastOrNull()
    session.leaveChat(group)
    assertNull(session.group)
    assertEquals(listOf<ULong>(3u), left)
  }

  /** Each Member that needs the person is told of (ADR 0120). */
  @Test
  fun anotherMemberThatNeedsYouCallsToo() {
    fun agent(status: AgentStatus, detail: String?) = AgentView("claude", "Claude", status, detail)
    val failed = agent(AgentStatus.ERROR, "dev: overloaded")
    val other = agent(AgentStatus.ERROR, "review: overloaded")
    assertTrue(other.calls(failed, group = true))
    assertFalse(failed.calls(failed, group = true))
    assertFalse(other.calls(failed, group = false))
    val paused = agent(AgentStatus.BLOCKED, null)
    assertFalse(paused.calls(agent(AgentStatus.BLOCKED, "dev: Bash"), group = true))
    assertTrue(agent(AgentStatus.DONE, null).calls(agent(AgentStatus.WORKING, "dev"), group = true))
    assertFalse(agent(AgentStatus.WORKING, "test").calls(failed, group = true))
  }

  @Test
  fun aGroupChatIsLeftUnderATerminal() {
    router.path.add(DeviceRoute.Pane(group))
    session.showChat(group)
    router.path.add(DeviceRoute.Pane(chat))
    session.leaveChat(group)
    assertNull(session.group)
  }

  @Test
  fun aHandoverThatEndsIsReportedUnlessItWasGivenUpHere() = runTest {
    suspend fun failure() = runCatching {
      session.handOver(chat, toChat = false, endOthers = false)
    }
      .exceptionOrNull()
    assertTrue(failure() is MobileException.Interrupted)
    duringHandover = { session.cancelHandover(chat) }
    assertNull(failure())
    duringHandover = {}
    assertTrue(failure() is MobileException.Interrupted)
  }

  @Test
  fun aDeviceNoLongerPairedLeavesNoDraft() {
    val other = PaneRef("desk2", 2u)
    preferences.keepDraft(chat, Draft("a secret"))
    preferences.keepDraft(other, Draft("another"))
    session.forget("desk")
    assertEquals(Draft(), preferences.draft(chat))
    assertEquals(Draft("another"), preferences.draft(other))
  }
}
