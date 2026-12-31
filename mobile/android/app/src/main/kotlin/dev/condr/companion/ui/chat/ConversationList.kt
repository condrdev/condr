package dev.condr.companion.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.Conversation
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.Outgoing
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.devices.ItemText
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatEditing
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatRowContent

/** How many rows from the first one on the page before it is asked for. */
private const val NEAR_THE_TOP = 12

/** How opaque what an edit lets go of is until then. */
private const val LEAVING = 0.4f

private val LazyListState.atEnd: Boolean
  get() = firstVisibleItemIndex == 0 && firstVisibleItemScrollOffset == 0

/** Where a long press asked what can be done with a row. */
private data class Held(val key: String, val row: String, val at: Offset)

/** What the list draws: the lines of `conversation`, then the messages on their way into it. */
private class Drawn(
  val conversation: Conversation,
  val lines: List<Line>,
  val sending: List<Outgoing>,
) {
  /** Every row but the one of what comes before. */
  val rows: Int
    get() = lines.size + sending.size
}

/**
 * The conversation, its end at the bottom (ADR 0115). It follows the end until a finger moves it
 * away, and a page that comes before the first row moves nothing.
 */
@Composable
fun ConversationList(
  chat: OpenChat,
  agent: String,
  steps: (row: String) -> Unit,
  step: (id: String) -> Unit,
  file: (turn: String, path: String) -> Unit,
  select: (row: String) -> Unit,
  modifier: Modifier = Modifier,
) {
  val list = rememberLazyListState()
  val scope = rememberCoroutineScope()
  val session = LocalStores.current.session
  val router = LocalStores.current.router
  var following by rememberSaveable { mutableStateOf(true) }
  var held by remember { mutableStateOf<Held?>(null) }
  val sideways = remember(chat) { Sideways() }
  LaunchedEffect(list) {
    snapshotFlow { list.isScrollInProgress to list.atEnd }
      .collect { (moving, atEnd) -> if (moving || atEnd) following = atEnd }
  }
  LaunchedEffect(chat) {
    snapshotFlow { chat.sendings }
      .collect {
        if (it > 0) {
          following = true
          list.requestScrollToItem(0)
        }
      }
  }
  // Only the width: the keyboard changes the height at every frame of its way in.
  var width by remember { mutableIntStateOf(0) }
  Box(modifier.onSizeChanged { width = it.width }) {
    if (width == 0) return@Box
    val paper = rememberPaper(width)
    var laid by remember(chat) { mutableStateOf<Drawn?>(null) }
    LaunchedEffect(chat, paper) {
      val layouts = Layouts(paper)
      // Together, so that a message is never in neither.
      snapshotFlow { chat.conversation to chat.writing.sending.filterNot { it.queues } }
        .conflate()
        .collect { (conversation, sending) ->
          val lines = withContext(Dispatchers.Default) { lines(conversation, layouts) }
          laid = Drawn(conversation, lines, sending)
        }
    }
    val drawn = laid ?: return@Box
    // The list keeps its first visible row in place, which would leave the end behind. Asked for
    // once the new rows are the list's: before that it is the end of the old ones.
    DisposableEffect(drawn) {
      if (following) list.requestScrollToItem(0)
      onDispose {}
    }
    val shown = drawn.lines
    // From the message that is edited on, all goes once it is sent.
    val edited = chat.writing.edit?.row
    val leaving =
      remember(shown, edited) {
        if (edited == null) -1 else shown.indexOfFirst { it.key == edited }
      }
    val sending = drawn.sending
    val earlier = chat.now?.earlier ?: ChatEarlier.Nothing
    LaunchedEffect(chat, list) {
      snapshotFlow {
        val info = list.layoutInfo
        val last = info.visibleItemsInfo.lastOrNull()?.index ?: 0
        val near = last >= info.totalItemsCount - NEAR_THE_TOP
        // What came is on screen before it is told whether it was enough.
        val settled = laid?.let {
          it.conversation === chat.conversation && it.rows + 1 == info.totalItemsCount
        }
        val wanted =
          near &&
            settled == true &&
            chat.now?.earlier is ChatEarlier.More &&
            chat.now?.updating == false &&
            chat.earlierProblem == null
        // A page may bring nothing of its own to see: the next is asked for all the same.
        wanted to chat.earlierPages
      }
        .distinctUntilChanged()
        .collect { (wanted, _) -> if (wanted) chat.loadEarlier() }
    }
    val fork: (String) -> Unit =
      remember(chat, router, session) {
        { row ->
          // The page's and not the menu's, which may be closed meanwhile.
          scope.launch {
            val forked = chat.fork(row)
            held = null
            if (forked != null) {
              // Its page closes if the Pane is not known yet.
              session.refresh()
              router.path.add(DeviceRoute.Pane(forked))
            }
          }
        }
      }
    val actions =
      remember(chat, steps, step, file) {
        RowActions(steps, step, file, hold = { key, row, at -> held = Held(key, row, at) })
      }
    LazyColumn(
      state = list,
      reverseLayout = true,
      contentPadding = PaddingValues(top = 8.dp, bottom = 16.dp),
      modifier = Modifier.fillMaxSize().testTag("conversation"),
    ) {
      items(count = sending.size, key = { "sending ${sending.lastIndex - it}" }) {
        Box(Modifier.alpha(if (leaving >= 0) LEAVING else 1f)) {
          SendingRow(sending[sending.lastIndex - it].parts, chat)
        }
      }
      items(
        count = shown.size,
        key = { shown[shown.lastIndex - it].key },
        contentType = {
          val line = shown[shown.lastIndex - it]
          ((line as? RowLine)?.row?.content ?: line)::class
        },
      ) { index ->
        val line = shown[shown.lastIndex - index]
        Box(Modifier.alpha(if (leaving in 0..shown.lastIndex - index) LEAVING else 1f)) {
          when (line) {
            is Piece ->
              PieceRow(
                line,
                sideways,
                hold =
                  remember(line.key, line.row) { { at -> held = Held(line.key, line.row, at) } },
              )
            is RowLine -> RowView(line, chat, agent, actions)
            is AnswerEnd -> AnswerEndRow(line, chat)
          }
          held
            ?.takeIf { it.key == line.key }
            ?.let { RowMenu(it, chat, select, fork) { held = null } }
        }
      }
      if (earlier !is ChatEarlier.Nothing && earlier !is ChatEarlier.Loading)
        item(key = "earlier") { Earlier(earlier, chat) }
    }
    if (earlier is ChatEarlier.Loading && chat.now?.phase !is ChatPhase.Problem)
      Restoring(Modifier.align(Alignment.Center))
    if (!following) {
      SmallFloatingActionButton(
        onClick = {
          following = true
          scope.launch { list.scrollToItem(0) }
        },
        modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
      ) {
        Icon(
          painterResource(R.drawable.ic_arrow_down),
          contentDescription = stringResource(R.string.go_to_end),
        )
      }
    }
  }
}

/**
 * Copy, and Select text on a page of its own: a row that grows cannot be selected from. A message
 * can be edited too, and another Chat begin with an answer.
 */
@Composable
private fun RowMenu(
  held: Held,
  chat: OpenChat,
  select: (String) -> Unit,
  fork: (String) -> Unit,
  dismiss: () -> Unit,
) {
  val session = LocalStores.current.session
  val scope = rememberCoroutineScope()
  Box(Modifier.offset { IntOffset(held.at.x.roundToInt(), held.at.y.roundToInt()) }.size(1.dp)) {
    DropdownMenu(expanded = true, onDismissRequest = dismiss) {
      DropdownMenuItem(
        text = { Text(stringResource(R.string.copy)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_copy), null) },
        onClick = {
          scope.launch {
            chat.text(held.row)?.let(session::copy)
            dismiss()
          }
        },
      )
      DropdownMenuItem(
        text = { Text(stringResource(R.string.select_text)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_text), null) },
        onClick = {
          dismiss()
          select(held.row)
        },
      )
      when (val content = chat.conversation.rows.firstOrNull { it.id == held.row }?.content) {
        is ChatRowContent.Message ->
          if (chat.canWrite && content.editing != ChatEditing.NO) {
            val compacted = content.editing == ChatEditing.COMPACTED
            DropdownMenuItem(
              text = {
                val reason = stringResource(R.string.edit_compacted).takeIf { compacted }
                ItemText(stringResource(R.string.edit), reason)
              },
              leadingIcon = { Icon(painterResource(R.drawable.ic_edit), null) },
              enabled = !compacted,
              onClick = {
                dismiss()
                chat.writing.edit(held.row, content.parts)
              },
            )
          }
        is ChatRowContent.Answer ->
          if (content.foot?.forks == true)
            DropdownMenuItem(
              text = { Text(stringResource(R.string.fork)) },
              leadingIcon = { Icon(painterResource(R.drawable.ic_branch), null) },
              trailingIcon = {
                if (chat.forking)
                  CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
              },
              enabled = !chat.forking,
              onClick = { fork(held.row) },
            )
        else -> {}
      }
    }
  }
}

/** The conversation is on its way: said only once it takes a while, or it would flash. */
@Composable
private fun Restoring(modifier: Modifier) {
  var late by remember { mutableStateOf(false) }
  LaunchedEffect(Unit) {
    delay(200)
    late = true
  }
  if (late)
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(10.dp),
      modifier = modifier.testTag("restoring"),
    ) {
      CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
      Text(
        stringResource(R.string.history_restoring),
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
      )
    }
}

/** What stands before the first row. */
@Composable
private fun Earlier(earlier: ChatEarlier, chat: OpenChat) {
  val problem = chat.earlierProblem
  when {
    earlier is ChatEarlier.Unreadable ->
      Problem(stringResource(R.string.history_unreadable), earlier.reason, failed = false)
    earlier is ChatEarlier.Dropped -> MarkerRow(stringResource(R.string.history_dropped))
    problem != null ->
      Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Problem(stringResource(R.string.history_not_loaded), problem, failed = false)
        TextButton(onClick = chat::loadEarlier) { Text(stringResource(R.string.retry)) }
      }
    else ->
      Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
        modifier = Modifier.fillMaxWidth().padding(16.dp),
      ) {
        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        Text(
          stringResource(R.string.history_loading),
          style = MaterialTheme.typography.labelMedium,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
      }
  }
}
