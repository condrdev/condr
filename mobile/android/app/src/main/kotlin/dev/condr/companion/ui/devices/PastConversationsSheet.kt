package dev.condr.companion.ui.devices

import android.text.format.DateFormat
import android.text.format.DateUtils
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SheetValue
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.PastList
import dev.condr.companion.model.days
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.agents.AgentMarks
import dev.condr.companion.ui.chat.SheetTitle
import java.util.Date
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.PastConversation
import uniffi.condr_mobile.WorkspaceView

/**
 * What the Agents' CLIs have recorded, of this Workspace or the whole computer, to go on with (ADR
 * 0115).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PastConversationsSheet(address: String, workspace: WorkspaceView, dismiss: () -> Unit) {
  val stores = LocalStores.current
  val session = stores.session
  val asking = rememberAsking()
  var everywhere by rememberSaveable { mutableStateOf(false) }
  var search by rememberSaveable { mutableStateOf("") }
  /** One whose folder is gone, waiting for the word to go on in this Workspace. */
  var gone by remember { mutableStateOf<Pair<PastConversation, Boolean>?>(null) }
  val past =
    remember(everywhere, search) {
      PastList { after ->
        session.pastConversations(address, workspace.id.takeIf { !everywhere }, search, after)
      }
    }
  LaunchedEffect(past) {
    // Not once for every letter.
    if (search.isNotEmpty()) delay(300)
    past.more()
  }

  fun open(conversation: PastConversation, inTerminal: Boolean, here: Boolean) {
    val pane = conversation.pane
    if (pane != null) {
      dismiss()
      stores.router.path.add(DeviceRoute.Pane(PaneRef(address, pane)))
      return
    }
    if (conversation.folderMissing && !here) {
      gone = conversation to inTerminal
      return
    }
    asking.run {
      try {
        val ref = session.openConversation(address, conversation, workspace.id, inTerminal, here)
        dismiss()
        stores.router.path.add(DeviceRoute.Pane(ref))
      } catch (_: MobileException.FolderMissing) {
        gone = conversation to inTerminal
      }
    }
  }

  gone?.let { (conversation, inTerminal) ->
    ConfirmDialog(
      title = stringResource(R.string.elsewhere_title, workspace.name),
      text = stringResource(R.string.elsewhere_text, conversation.folder, workspace.root),
      confirm = stringResource(R.string.go_on),
      dismiss = { gone = null },
      ends = false,
    ) {
      open(conversation, inTerminal, here = true)
    }
  }
  ModalBottomSheet(
    onDismissRequest = dismiss,
    sheetState =
      rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
  ) {
    SheetTitle(stringResource(R.string.past_conversations)) {
      if (asking.working)
        CircularProgressIndicator(Modifier.padding(12.dp).size(20.dp), strokeWidth = 2.dp)
    }
    SingleChoiceSegmentedButtonRow(
      Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    ) {
      listOf(
          workspace.name,
          stringResource(R.string.all_on_device, session.device(address)?.label.orEmpty()),
        )
        .forEachIndexed { index, label ->
          SegmentedButton(
            selected = everywhere == (index == 1),
            onClick = { everywhere = index == 1 },
            shape = SegmentedButtonDefaults.itemShape(index, 2),
            icon = {},
            label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
          )
        }
    }
    OutlinedTextField(
      value = search,
      onValueChange = { search = it },
      singleLine = true,
      placeholder = { Text(stringResource(R.string.search)) },
      leadingIcon = { Icon(painterResource(R.drawable.ic_search), null, Modifier.size(20.dp)) },
      keyboardOptions = VERBATIM,
      modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    )
    asking.error?.let { Problem(it) }
    PastRows(past, open = { conversation, inTerminal -> open(conversation, inTerminal, false) })
  }
}

@Composable
private fun PastRows(past: PastList, open: (PastConversation, inTerminal: Boolean) -> Unit) {
  val list = rememberLazyListState()
  val scope = rememberCoroutineScope()
  LaunchedEffect(past, list) {
    snapshotFlow {
      val info = list.layoutInfo
      val last = info.visibleItemsInfo.lastOrNull()?.index ?: 0
      // The page that just came is laid out only later.
      val laidOut = info.totalItemsCount >= past.conversations.size
      past.next.takeIf { laidOut && last >= info.totalItemsCount - 8 }
    }
      .collect { if (it != null) past.more() }
  }
  LazyColumn(
    state = list,
    modifier = Modifier.fillMaxWidth().fillMaxHeight().testTag("past"),
  ) {
    val none = past.isWhole && past.conversations.isEmpty() && past.failures.isEmpty()
    if (none)
      item {
        Text(
          stringResource(R.string.no_past_conversations),
          color = MaterialTheme.colorScheme.onSurfaceVariant,
          modifier = Modifier.padding(24.dp),
        )
      }
    for ((day, conversations) in days(past.conversations)) {
      item(key = "day $day") { DayHeading(conversations.first().updatedAt.toLong()) }
      conversationRows(conversations, open)
    }
    items(past.failures) {
      Problem(stringResource(R.string.conversations_unread, it.agent.label, it.message))
    }
    past.problem?.let { problem ->
      item {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
          Problem(problem)
          TextButton(onClick = { scope.launch { past.retry() } }) {
            Text(stringResource(R.string.retry))
          }
        }
      }
    }
    if (past.loading)
      item(key = "loading") {
        Box(Modifier.fillMaxWidth().padding(20.dp), contentAlignment = Alignment.Center) {
          CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
        }
      }
  }
}

private fun LazyListScope.conversationRows(
  conversations: List<PastConversation>,
  open: (PastConversation, inTerminal: Boolean) -> Unit,
) {
  items(conversations, key = { "${it.agent.kind} ${it.session}" }) { conversation ->
    // One Condr has no Chat for goes on in a terminal.
    ConversationRow(conversation) { inTerminal ->
      open(conversation, inTerminal || !conversation.agent.chat)
    }
  }
}

@Composable
private fun DayHeading(at: Long) {
  val context = LocalContext.current
  Text(
    when {
      DateUtils.isToday(at) -> stringResource(R.string.today)
      DateUtils.isToday(at + DateUtils.DAY_IN_MILLIS) -> stringResource(R.string.yesterday)
      else -> DateFormat.getMediumDateFormat(context).format(Date(at))
    },
    style = MaterialTheme.typography.labelLarge,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(start = 24.dp, top = 16.dp, bottom = 4.dp).semantics { heading() },
  )
}

/** A conversation, which a tap goes on with in a Chat and a long press can in a terminal. */
@Composable
private fun ConversationRow(
  conversation: PastConversation,
  open: (inTerminal: Boolean) -> Unit,
) {
  val context = LocalContext.current
  var menu by remember { mutableStateOf(false) }
  Box {
    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
      DropdownMenuItem(
        text = { Text(stringResource(R.string.open_in_terminal)) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_terminal), null) },
        onClick = {
          menu = false
          open(true)
        },
      )
    }
    ListItem(
      headlineContent = {
        Text(conversation.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
      },
      supportingContent = {
        val under =
          when {
            conversation.pane != null -> stringResource(R.string.is_open)
            conversation.folderMissing -> stringResource(R.string.folder_gone)
            else -> listOfNotNull(conversation.folderName, conversation.branch).joinToString(" · ")
          }
        Text(under, maxLines = 1, overflow = TextOverflow.Ellipsis)
      },
      leadingContent = {
        Icon(
          painterResource(AgentMarks.resource(conversation.agent.kind) ?: R.drawable.ic_chat),
          contentDescription = conversation.agent.label,
          modifier = Modifier.size(20.dp),
        )
      },
      trailingContent = {
        Text(
          DateFormat.getTimeFormat(context).format(Date(conversation.updatedAt.toLong())),
          style = MaterialTheme.typography.labelMedium,
        )
      },
      colors = ListItemDefaults.colors(containerColor = Color.Transparent),
      modifier =
        Modifier.combinedClickable(
            onClickLabel = stringResource(R.string.opens_chat),
            onLongClickLabel = stringResource(R.string.actions),
            onLongClick = if (conversation.pane == null) ({ menu = true }) else null,
            onClick = { open(false) },
          )
          .padding(horizontal = 8.dp),
    )
  }
}
