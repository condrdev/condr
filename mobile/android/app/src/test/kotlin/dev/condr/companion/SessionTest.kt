package dev.condr.companion

import android.content.ContextWrapper
import dev.condr.companion.model.Alerts
import dev.condr.companion.model.Draft
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Preferences
import dev.condr.companion.model.Router
import dev.condr.companion.model.Session
import dev.condr.companion.persistence.SavedDeviceStore
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatEnded
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NoHandle

/** What is on screen, a terminal or a Chat, against a library that only answers (ADR 0115). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class SessionTest {
  @get:Rule val folder = TemporaryFolder()

  private val dispatcher = StandardTestDispatcher()
  private val preferences = Preferences.inMemory()

  /** The Pane whose terminal the library was last told is on screen; none for a Chat. */
  private var watched: ULong? = null
  private var refusal: MobileException? = null
  private var whileSwitching: () -> Unit = {}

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

      override fun switchAgent(
        address: String,
        pane: ULong,
        toChat: Boolean,
        endOthers: Boolean,
      ) {
        whileSwitching()
        throw MobileException.Interrupted("dropped")
      }
    }

  private val session by lazy {
    val context =
      object : ContextWrapper(null) {
        override fun getCacheDir(): File = folder.root
      }
    val saved = SavedDeviceStore.ephemeral(context)
    Session(client, "", saved, Alerts(), Router(), context, preferences)
  }

  private val terminal = PaneRef("desk", 1u)
  private val chat = PaneRef("desk", 2u)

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

  @Test
  fun aSwitchThatEndsIsReportedUnlessItWasGivenUpHere() = runTest {
    suspend fun failure() = runCatching {
      session.switchAgent(chat, toChat = false, endOthers = false)
    }
      .exceptionOrNull()
    assertTrue(failure() is MobileException.Interrupted)
    whileSwitching = { session.cancelSwitch(chat) }
    assertNull(failure())
    whileSwitching = {}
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
