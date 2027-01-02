package dev.condr.companion.ui.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.OpenRoom
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.fileName
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.PageToasts
import uniffi.condr_mobile.ChatDiff
import uniffi.condr_mobile.ChatRowContent

/** A page of the Chat's or group chat's own over it, which reads the same open one. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun UnderRoom(
  ref: PaneRef,
  title: String,
  actions: @Composable (OpenRoom) -> Unit,
  content: @Composable BoxScope.(OpenRoom) -> Unit,
) {
  val stores = LocalStores.current
  HoldChat(ref)
  val room = stores.session.room(ref)
  Scaffold(
    topBar = {
      TopAppBar(
        navigationIcon = {
          IconButton(onClick = { stores.router.path.removeLastOrNull() }) {
            Icon(
              Icons.AutoMirrored.Filled.ArrowBack,
              contentDescription = stringResource(R.string.back),
            )
          }
        },
        title = {
          Text(
            title,
            style = MaterialTheme.typography.titleMedium,
            maxLines = 1,
            overflow = TextOverflow.StartEllipsis,
          )
        },
        actions = { room?.let { actions(it) } },
      )
    },
  ) { insets ->
    Column(Modifier.fillMaxSize().padding(insets)) {
      Box(Modifier.weight(1f).fillMaxWidth()) { room?.let { content(it) } }
      PageToasts()
    }
  }
}

/** A row's text as it was written, to select from: one that grows cannot be selected in place. */
@Composable
fun ChatTextPage(route: DeviceRoute.ChatText) {
  val session = LocalStores.current.session
  var text by remember { mutableStateOf<String?>(null) }
  UnderRoom(
    route.ref,
    stringResource(R.string.select_text),
    actions = {
      IconButton(onClick = { text?.let(session::copy) }) {
        Icon(
          painterResource(R.drawable.ic_copy),
          contentDescription = stringResource(R.string.copy),
        )
      }
    },
  ) { room ->
    LaunchedEffect(room, room.conversation) {
      // It stays as it was read, so that a selection does too.
      if (text == null) text = room.text(route.row)
    }
    SelectionContainer {
      Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).testTag("whole text"),
      ) {
        // Whole lines, as a line end is copied between two parts.
        for (part in inPieces(text.orEmpty(), most = Int.MAX_VALUE)) Text(
          part,
          style = MaterialTheme.typography.bodyLarge,
          modifier = Modifier.fillMaxWidth().padding(horizontal = MARGIN),
        )
        Box(Modifier.padding(bottom = 32.dp))
      }
    }
  }
}

/** What a Turn changed in one file. */
@Composable
fun ChatFilePage(route: DeviceRoute.ChatFile) {
  var wraps by rememberSaveable { mutableStateOf(true) }
  UnderRoom(
    route.ref,
    fileName(route.path),
    actions = { WrapButton(wraps) { wraps = it } },
  ) { chat ->
    if (chat !is OpenChat) return@UnderRoom
    // Its own row alone says that they changed, not a later answer that grows.
    val row =
      remember(chat.conversation, route) {
        chat.conversation.rows.firstOrNull {
          (it.content as? ChatRowContent.Files)?.turn == route.turn
        }
      }
    val diffs by
      produceState<List<ChatDiff>?>(null, chat, row) {
        value = chat.changedFile(route.turn, route.path)
      }
    val shown = diffs
    if (shown == null) {
      CircularProgressIndicator(Modifier.align(Alignment.Center))
      return@UnderRoom
    }
    val across = remember { Across() }
    LazyColumn(Modifier.fillMaxSize().testTag("diff")) {
      for ((index, diff) in shown.withIndex()) {
        item(key = "file $index") { DiffFile(diff) }
        diffLines(diff, "$index", wraps, across)
      }
      item { Box(Modifier.padding(bottom = 32.dp)) }
    }
  }
}
