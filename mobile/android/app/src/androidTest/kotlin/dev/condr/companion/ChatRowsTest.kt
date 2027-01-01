package dev.condr.companion

import android.content.ContextWrapper
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.isDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import dev.condr.companion.demo.DemoChatState
import dev.condr.companion.demo.DemoScene
import dev.condr.companion.model.Draft
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.Writing
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.chat.ConversationList
import dev.condr.companion.ui.chat.ImageStrip
import dev.condr.companion.ui.chat.PieceRow
import dev.condr.companion.ui.chat.QueueBox
import dev.condr.companion.ui.chat.Sideways
import dev.condr.companion.ui.chat.rememberPieces
import dev.condr.companion.ui.theme.CondrTheme
import java.util.concurrent.CountDownLatch
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.condr_mobile.Chat
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatBlockContent
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatColumn
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatEditing
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatNow
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatQueue
import uniffi.condr_mobile.ChatQueued
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.ChatSent
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NoHandle
import uniffi.condr_mobile.RichText
import uniffi.condr_mobile.TextSpan
import uniffi.condr_mobile.TextStyle

/** The conversation's list and its rows against a library that only answers (ADR 0115). */
class ChatRowsTest {
  @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

  /** A Chat whose earlier pages hold nothing that shows, the last of them `pages` pages away. */
  private class Library(
    private var pages: Int,
    rows: Int = 1,
    private val queue: ChatQueue? = null,
  ) : Chat(NoHandle) {
    @Volatile var asked = 0
    @Volatile var refusal: MobileException? = null
    val answers = CountDownLatch(1)
    @Volatile private var rows = List(rows) { message("$it", "Why does it flicker? $it") }
    private var told = emptyList<ChatRow>()

    override fun take() =
      ChatChanges(
        rows.takeIf { it != told }?.map { it.id },
        (rows - told.toSet()).also { told = rows },
        emptyList(),
        now(if (pages == 0) ChatEarlier.Nothing else ChatEarlier.More),
        queue,
        null,
        null,
        false,
      )

    override fun loadEarlier() {
      asked += 1
      refusal?.let { throw it }
      pages -= 1
    }

    override fun send(parts: List<ChatPart>, steer: Boolean): ChatSent {
      answers.await()
      rows += message("sent", (parts.single() as ChatPart.Text).text)
      return ChatSent.Delivered
    }

    override fun image(id: String): ByteArray = throw MobileException.Refused("gone")

    override fun leave() {}

    private fun message(id: String, text: String) =
      ChatRow(
        id,
        ChatRowContent.Message(
          id,
          listOf(ChatPart.Text(text)),
          null,
          0u,
          false,
          false,
          false,
          ChatEditing.NO,
        ),
      )

    private fun now(earlier: ChatEarlier) =
      ChatNow(
        updating = false,
        ended = null,
        empty = false,
        earlier = earlier,
        phase = ChatPhase.Ready,
        running = false,
        todo = emptyList(),
        subagents = emptyList(),
        mode = null,
        model = null,
        effort = null,
        fast = false,
        ultracode = false,
        context = null,
        working = queue != null,
        steers = queue != null,
        handsOver = false,
        takesImages = true,
        suggestion = emptyList(),
      )
  }

  private fun show(content: @Composable () -> Unit) {
    lateinit var stores: Stores
    compose.runOnUiThread {
      val app = compose.activity.application as CompanionApplication
      stores = app.stores(DemoScene.CHAT, DemoChatState.EMPTY)
    }
    compose.setContent {
      CompositionLocalProvider(LocalStores provides stores) { CondrTheme { content() } }
    }
  }

  private fun open(
    library: Library,
    content: @Composable (OpenChat) -> Unit = {
      ConversationList(it, "Claude", {}, {}, { _, _ -> }, {}, Modifier.fillMaxSize())
    },
  ): OpenChat {
    lateinit var chat: OpenChat
    compose.runOnUiThread { chat = OpenChat(PaneRef("desk", 1u), library, Writing(Draft()) {}, {}) }
    show { content(chat) }
    return chat
  }

  private fun string(id: Int) = compose.activity.getString(id)

  private fun shows(text: String) =
    compose.waitUntil(5_000) { compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }

  @Test
  fun pagesThatShowNothingNewAreFollowedToTheFirst() {
    val library = Library(pages = 4)
    val chat = open(library)
    compose.waitUntil(5_000) { chat.earlierPages == 4 }
    compose.waitForIdle()
    assertEquals(4, library.asked)
  }

  @Test
  fun aPageThatFailedIsAskedForAgainOnlyByThePerson() {
    val library = Library(pages = 1).apply { refusal = MobileException.Connection("offline") }
    open(library)
    shows(string(R.string.history_not_loaded))
    compose.waitForIdle()
    assertEquals(1, library.asked)
    compose.onNodeWithText("offline").assertExists()
    library.refusal = null
    compose.onNodeWithText(string(R.string.retry)).performClick()
    compose.waitUntil(5_000) { library.asked == 2 }
    compose.waitUntil(5_000) {
      compose
        .onAllNodesWithText(string(R.string.history_not_loaded))
        .fetchSemanticsNodes()
        .isEmpty()
    }
  }

  @Test
  fun aMessageOnItsWayStandsWhereItWillBe() {
    val library = Library(pages = 0, rows = 20)
    val chat = open(library)
    shows("Why does it flicker? 19")
    compose.runOnUiThread {
      chat.writing.set("Fix it")
      chat.send(steer = false)
    }
    val sending =
      SemanticsMatcher.expectValue(
        SemanticsProperties.StateDescription,
        string(R.string.sending),
      )
    compose.waitUntil(5_000) { compose.onAllNodes(sending).fetchSemanticsNodes().size == 1 }
    compose.onNodeWithText("Fix it").assertIsDisplayed()
    library.answers.countDown()
    compose.waitUntil(5_000) { compose.onAllNodes(sending).fetchSemanticsNodes().isEmpty() }
    compose.onAllNodesWithText("Fix it").assertCountEquals(1)
    compose.onNodeWithText("Fix it").assertIsDisplayed()
  }

  /** What is to take another's place never joins the Turn under way. */
  @Test
  fun aQueuedEditIsMarkedAndNotSentNow() {
    fun queued(text: String, edits: String?) =
      ChatQueued(text, listOf(ChatPart.Text(text)), false, null, false, edits)
    val queue = ChatQueue(listOf(queued("Then commit", null), queued("Fix it", "0")), null, false)
    open(Library(pages = 0, queue = queue)) { QueueBox(it, "Claude") }
    shows("Fix it")
    fun count(id: Int, count: Int) =
      compose.onAllNodesWithContentDescription(string(id)).assertCountEquals(count)
    count(R.string.edit_message, 1)
    count(R.string.send_now, 1)
    count(R.string.take_back, 2)
  }

  /** A table with a link, as the preview of something to choose. */
  @Test
  fun aLinkInATableIsOpenedAndATapBesideItIsForWhatTheTableStandsIn() {
    val opened = ArrayList<String?>()
    var chosen = 0
    val address = "https://condr.dev"
    val link = RichText("condr", listOf(TextSpan(0u, 5u, TextStyle.Link(address))))
    val table =
      ChatBlockContent.Table(
        listOf(ChatColumn.LEADING, ChatColumn.TRAILING),
        listOf(RichText("Site", emptyList()), RichText("What", emptyList())),
        listOf(listOf(link, RichText("Docs", emptyList()))),
      )
    show {
      val context = LocalContext.current
      val recording =
        object : ContextWrapper(context) {
          override fun startActivity(intent: Intent) {
            opened += intent.dataString
          }
        }
      CompositionLocalProvider(LocalContext provides recording) {
        val width = LocalWindowInfo.current.containerSize.width
        Column(Modifier.clickable { chosen += 1 }) {
          val blocks = listOf(ChatBlock(0u, emptyList(), null, table))
          rememberPieces(blocks, width)?.forEach { PieceRow(it, Sideways()) }
        }
      }
    }
    val row = compose.onNodeWithText("condr, Docs", useUnmergedTree = true)
    compose.waitUntil(5_000) { row.isDisplayed() }
    row.performTouchInput { click(Offset(24.dp.toPx(), 14.dp.toPx())) }
    compose.waitForIdle()
    assertEquals(listOf(address) to 0, opened to chosen)
    row.performTouchInput { click(Offset(width - 4.dp.toPx(), 14.dp.toPx())) }
    compose.waitForIdle()
    assertEquals(1 to 1, opened.size to chosen)
    val action = row.fetchSemanticsNode().config[SemanticsActions.CustomActions].single()
    assertEquals(compose.activity.getString(R.string.open_link, "condr"), action.label)
    compose.runOnUiThread { action.action() }
    assertEquals(2, opened.size)
  }

  @Test
  fun anImageTheDeviceDoesNotHaveKeepsItsPlaceAndOpensNothing() {
    open(Library(pages = 0)) { ImageStrip(listOf(ChatImage("a", "image/png", "a.png", 1u)), it) }
    compose.waitForIdle()
    compose.onNodeWithContentDescription("a.png").assertIsDisplayed().assertHasNoClickAction()
  }
}
