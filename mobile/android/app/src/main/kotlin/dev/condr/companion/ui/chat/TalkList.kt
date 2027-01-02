package dev.condr.companion.ui.chat

import androidx.compose.foundation.interaction.collectIsDraggedAsState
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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import dev.condr.companion.model.OpenRoom
import dev.condr.companion.model.Outgoing
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.ToEnd
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.ChatEarlier

/** How many rows from the first one on the page before it is asked for. */
private const val NEAR_THE_TOP = 12

/** How opaque what an edit lets go of is until then. */
private const val LEAVING = 0.4f

private val LazyListState.atEnd: Boolean
  get() = firstVisibleItemIndex == 0 && firstVisibleItemScrollOffset == 0

/** Where a long press asked what can be done with a row. */
data class Held(val key: String, val row: String, val at: Offset)

/**
 * What the list draws: the lines of `conversation`, then the messages on their way into it, then
 * the lines that trail.
 */
private class Drawn(val conversation: Any, made: List<Line>, val sending: List<Outgoing>) {
  val lines = made.filterNot { it.trails }
  val tail = made.filter { it.trails }

  /** Every row but the one of what comes before. */
  val rows: Int
    get() = lines.size + sending.size + tail.size

  /** Where the list, whose first row is the last of these, has the one of this key; -1 for none. */
  fun index(key: Any): Int {
    val line = lines.indexOfLast { it.key == key }
    return if (line >= 0) rows - 1 - line else tail.asReversed().indexOfFirst { it.key == key }
  }
}

/**
 * Keeps the topmost row in sight where it is. By itself the list keeps the lowest, and what is
 * written there would push up all that is read.
 */
private fun LazyListState.hold(drawn: Drawn) {
  for (row in layoutInfo.visibleItemsInfo.asReversed()) {
    val index = drawn.index(row.key)
    if (index >= 0) return requestScrollToItem(index, -row.offset)
  }
}

/**
 * What was said in a Chat (ADR 0115) or a group chat (ADR 0120), its end at the bottom. It follows
 * the end until a finger moves it away, and a page that comes before the first row moves nothing.
 */
@Composable
fun <C : Any> TalkList(
  room: OpenRoom,
  /** What `room` shows, read again for every change. */
  conversation: () -> C,
  /** It as rows of the list; called off the main thread. */
  lines: (C, Layouts) -> List<Line>,
  sendingRow: @Composable (Outgoing) -> Unit,
  /** What a long press offers. */
  menu: @Composable (Held, dismiss: () -> Unit) -> Unit,
  modifier: Modifier = Modifier,
  /** The row from which on all goes once what is edited is sent. */
  edited: String? = null,
  /** A line that is no [Piece]. */
  row: @Composable (Line, hold: (Held) -> Unit) -> Unit,
) {
  val list = rememberLazyListState()
  val scope = rememberCoroutineScope()
  var following by rememberSaveable { mutableStateOf(true) }
  val dragged by list.interactionSource.collectIsDraggedAsState()
  var held by remember { mutableStateOf<Held?>(null) }
  val sideways = remember(room) { Sideways() }
  val hold = remember { { asked: Held -> held = asked } }
  LaunchedEffect(list) {
    snapshotFlow { list.isScrollInProgress to list.atEnd }
      .collect { (moving, atEnd) -> if (moving || atEnd) following = atEnd }
  }
  LaunchedEffect(room) {
    snapshotFlow { room.sendings }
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
    var laid by remember(room) { mutableStateOf<Drawn?>(null) }
    LaunchedEffect(room, paper) {
      val layouts = Layouts(paper)
      // Together, so that a message is never in neither.
      snapshotFlow { conversation() to room.writing.sending.filterNot { it.queues } }
        .conflate()
        .collect { (said, sending) ->
          val made = withContext(Dispatchers.Default) { lines(said, layouts) }
          laid = Drawn(said, made, sending)
        }
    }
    val drawn = laid ?: return@Box
    // The list keeps its first visible row in place, which would leave the end behind. Asked for
    // once the new rows are the list's: before that it is the end of the old ones.
    DisposableEffect(drawn) {
      val moves = list.isScrollInProgress
      // `following` hears of a finger that has just set off only after this.
      if (if (moves) list.atEnd else following) list.requestScrollToItem(0)
      // It would stop a list that runs on by itself.
      else if (!moves || dragged) list.hold(drawn)
      onDispose {}
    }
    val shown = drawn.lines
    val leaving =
      remember(shown, edited) {
        if (edited == null) -1 else shown.indexOfFirst { it.key == edited }
      }
    val sending = drawn.sending
    val earlier = room.earlier
    LaunchedEffect(room, list) {
      snapshotFlow {
        val info = list.layoutInfo
        val last = info.visibleItemsInfo.lastOrNull()?.index ?: 0
        val near = last >= info.totalItemsCount - NEAR_THE_TOP
        // What came is on screen before it is told whether it was enough.
        val settled = laid?.let {
          it.conversation === room.conversation && it.rows + 1 == info.totalItemsCount
        }
        val wanted =
          near &&
            settled == true &&
            room.earlier is ChatEarlier.More &&
            !room.updating &&
            room.earlierProblem == null
        // A page may bring nothing of its own to see: the next is asked for all the same.
        wanted to room.earlierPages
      }
        .distinctUntilChanged()
        .collect { (wanted, _) -> if (wanted) room.loadEarlier() }
    }
    LazyColumn(
      state = list,
      reverseLayout = true,
      contentPadding = PaddingValues(top = 8.dp, bottom = 16.dp),
      modifier = Modifier.fillMaxSize().testTag("conversation"),
    ) {
      items(drawn.tail.asReversed(), key = { it.key }, contentType = { it.type }) { row(it, hold) }
      items(count = sending.size, key = { "sending ${sending.lastIndex - it}" }) {
        Box(Modifier.alpha(if (leaving >= 0) LEAVING else 1f)) {
          sendingRow(sending[sending.lastIndex - it])
        }
      }
      items(
        count = shown.size,
        key = { shown[shown.lastIndex - it].key },
        contentType = { shown[shown.lastIndex - it].type },
      ) { index ->
        val line = shown[shown.lastIndex - index]
        Box(Modifier.alpha(if (leaving in 0..shown.lastIndex - index) LEAVING else 1f)) {
          if (line is Piece)
            PieceRow(
              line,
              sideways,
              hold = remember(line.key, line.row) { { at -> hold(Held(line.key, line.row, at)) } },
            )
          else row(line, hold)
          held
            ?.takeIf { it.key == line.key }
            ?.let { asked ->
              Box(
                Modifier.offset { IntOffset(asked.at.x.roundToInt(), asked.at.y.roundToInt()) }
                  .size(1.dp),
              ) {
                DropdownMenu(expanded = true, onDismissRequest = { held = null }) {
                  menu(asked) { held = null }
                }
              }
            }
        }
      }
      if (earlier !is ChatEarlier.Nothing && earlier !is ChatEarlier.Loading)
        item(key = "earlier") { Earlier(earlier, room) }
    }
    if (earlier is ChatEarlier.Loading) Restoring(Modifier.align(Alignment.Center))
    if (!following) {
      ToEnd(stringResource(R.string.go_to_end), 12.dp) {
        following = true
        scope.launch { list.scrollToItem(0) }
      }
    }
  }
}

/** Copy, and Select text on a page of its own: a row that grows cannot be selected from. */
@Composable
fun TextItems(row: String, room: OpenRoom, select: (String) -> Unit, dismiss: () -> Unit) {
  val session = LocalStores.current.session
  val scope = rememberCoroutineScope()
  DropdownMenuItem(
    text = { Text(stringResource(R.string.copy)) },
    leadingIcon = { Icon(painterResource(R.drawable.ic_copy), null) },
    onClick = {
      scope.launch {
        room.text(row)?.let(session::copy)
        dismiss()
      }
    },
  )
  DropdownMenuItem(
    text = { Text(stringResource(R.string.select_text)) },
    leadingIcon = { Icon(painterResource(R.drawable.ic_text), null) },
    onClick = {
      dismiss()
      select(row)
    },
  )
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
private fun Earlier(earlier: ChatEarlier, room: OpenRoom) {
  val problem = room.earlierProblem
  when {
    earlier is ChatEarlier.Unreadable ->
      Problem(stringResource(R.string.history_unreadable), earlier.reason, failed = false)
    earlier is ChatEarlier.Dropped -> MarkerRow(stringResource(R.string.history_dropped))
    problem != null ->
      Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Problem(stringResource(R.string.history_not_loaded), problem, failed = false)
        TextButton(onClick = room::loadEarlier) { Text(stringResource(R.string.retry)) }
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
