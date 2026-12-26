package dev.condr.companion.ui.chat

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.connected
import dev.condr.companion.model.pane
import dev.condr.companion.ui.ErrorToast
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.NoticeToast
import dev.condr.companion.ui.PaneTitle
import dev.condr.companion.ui.SwitchItem
import dev.condr.companion.ui.devices.ClosePaneDialog
import dev.condr.companion.ui.devices.ClosePaneItem
import dev.condr.companion.ui.devices.runsAgent
import dev.condr.companion.ui.rememberSwitching
import dev.condr.companion.ui.theme.phrased
import kotlinx.coroutines.launch
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatProblem
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

/** How much of the height a Request or a long message may take from the conversation. */
const val FOOT_SHARE = 0.72f

/** Which sheet stands over the page. */
private sealed interface Sheet {
  /** None for the subagents that still work after their Turn. */
  data class Steps(val turn: String?) : Sheet

  data class Runs(val at: RunsWith?) : Sheet

  data object Add : Sheet
}

/** Opens the Chat for as long as it or a page of its own is on screen, a rotation included. */
@Composable
fun HoldChat(ref: PaneRef) {
  val stores = LocalStores.current
  val activity = LocalActivity.current
  DisposableEffect(ref) {
    stores.session.showChat(ref, stores.preferences)
    onDispose {
      val stays =
        activity?.isChangingConfigurations == true ||
          stores.router.path.any { it.pane == ref } && stores.session.pane(ref)?.chat == true
      if (!stays) stores.session.leaveChat(ref)
    }
  }
}

/** A Pane's Chat (ADR 0115): the conversation, and at the bottom all that is done in it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatPage(ref: PaneRef) {
  val stores = LocalStores.current
  val session = stores.session
  val router = stores.router
  val pane = session.pane(ref)
  val device = session.device(ref.address)
  val workspace = session.workspace(ref)
  if (pane == null || device == null || workspace == null) {
    // Closed or forgotten while this page was up, as for a terminal (ADR 0047).
    LaunchedEffect(device?.connected) { if (device?.connected == true) router.close(ref) }
    Box(Modifier.fillMaxSize())
    return
  }
  HoldChat(ref)
  val chat = session.chat?.takeIf { it.ref == ref }
  val switch = rememberSwitching(ref, pane)
  var closing by remember { mutableStateOf(false) }
  if (closing) ClosePaneDialog(ref, pane) { closing = false }
  val squeezed = isSqueezed()
  Scaffold(
    topBar = {
      if (squeezed) return@Scaffold
      TopAppBar(
        navigationIcon = {
          IconButton(onClick = { router.path.removeLastOrNull() }) {
            Icon(
              Icons.AutoMirrored.Filled.ArrowBack,
              contentDescription = stringResource(R.string.back),
            )
          }
        },
        title = { PaneTitle(pane, workspace, device, updating = chat?.now?.updating == true) },
        actions = {
          var menu by remember { mutableStateOf(false) }
          IconButton(onClick = { menu = true }) {
            Icon(Icons.Filled.MoreVert, contentDescription = stringResource(R.string.more))
          }
          DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            if (chat?.now?.switches == true)
              SwitchItem(toChat = false) {
                menu = false
                switch()
              }
            ClosePaneItem(chat = true) {
              menu = false
              if (pane.runsAgent && chat?.now?.empty != true) closing = true
              else session.closeTerminal(ref)
            }
          }
        },
      )
    },
  ) { insets ->
    val direction = LocalLayoutDirection.current
    // The foot keeps the bottom inset itself, so that a Request reaches the edge.
    Column(
      Modifier.fillMaxSize()
        .padding(
          top = insets.calculateTopPadding(),
          start = insets.calculateStartPadding(direction),
          end = insets.calculateEndPadding(direction),
        ),
    ) {
      if (chat == null) NotLoaded(null) { session.showChat(ref, stores.preferences) }
      else ChatBody(chat, pane, workspace)
    }
  }
}

@Composable
private fun NotLoaded(detail: String?, again: () -> Unit) {
  Column(Modifier.padding(horizontal = 12.dp)) {
    FootProblem(stringResource(R.string.chat_not_loaded), detail) {
      TextButton(onClick = again) { Text(stringResource(R.string.retry)) }
    }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.ChatBody(
  chat: OpenChat,
  pane: PaneView,
  workspace: WorkspaceView,
) {
  val stores = LocalStores.current
  val session = stores.session
  val path = stores.router.path
  val ref = chat.ref
  val agent = pane.agent
  val label = agent?.label.orEmpty()
  val now = chat.now
  val adding = rememberAdding(chat)
  val focus = remember { FocusRequester() }
  val focusManager = LocalFocusManager.current
  var typing by remember { mutableStateOf(false) }
  var sheet by remember { mutableStateOf<Sheet?>(null) }

  when (val open = sheet) {
    is Sheet.Steps -> StepsSheet(chat, open.turn) { sheet = null }
    is Sheet.Runs -> RunsWithSheet(chat, agent, open.at) { sheet = null }
    is Sheet.Add ->
      AddSheet(
        adding,
        commands = {
          // They are listed for what a message begins with.
          if (chat.writing.typed.text.isBlank()) chat.writing.set("/")
          focus.requestFocus()
        },
      ) {
        sheet = null
      }
    null -> {}
  }

  val problem = now?.phase as? ChatPhase.Problem
  if (problem != null && problem.kind in WHOLE_PAGE) {
    // Another Agent, chosen in a sheet, might ask for the folder first.
    LaunchedEffect(problem.kind) { sheet = null }
    ProblemPage(problem, label, pane.directory ?: workspace.root, chat, ref)
    return
  }
  Box(Modifier.weight(1f).fillMaxWidth()) {
    when {
      now == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
      now.empty && chat.conversation.rows.isEmpty() ->
        Text(
          stringResource(R.string.chat_empty, label),
          style = MaterialTheme.typography.headlineSmall.phrased,
          textAlign = TextAlign.Center,
          modifier = Modifier.align(Alignment.Center).padding(32.dp).semantics { heading() },
        )
      else ->
        ConversationList(
          chat,
          label,
          steps = remember(chat) { { turn -> sheet = Sheet.Steps(turn) } },
          file =
            remember(chat) { { turn, file -> path.add(DeviceRoute.ChatFile(ref, turn, file)) } },
          select = remember(chat) { { row -> path.add(DeviceRoute.ChatText(ref, row)) } },
          Modifier.fillMaxSize(),
        )
    }
  }
  val request = chat.requests.firstOrNull()
  // One that comes while something is written waits as a line, so that no tap meant for a key
  // answers it.
  val keyboard = WindowInsets.isImeVisible
  var folded by rememberSaveable(request?.id) { mutableStateOf(typing && keyboard) }
  Column(horizontalAlignment = Alignment.CenterHorizontally) {
    NoticeToast()
    ErrorToast()
  }
  if (request != null && !folded) {
    RequestDock(request, chat, label) { folded = true }
    return
  }
  val squeezed = isSqueezed()
  Column(
    Modifier.navigationBarsPadding()
      .imePadding()
      .atMost(if (squeezed) 1f else FOOT_SHARE)
      .padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
  ) {
    now?.ended?.let { reason ->
      NotLoaded(reason) {
        session.leaveChat(ref)
        session.showChat(ref, stores.preferences)
      }
    }
    if (problem != null)
      ProblemLine(problem, chat, label) { path.add(DeviceRoute.Pane(PaneRef(ref.address, it))) }
    if (!squeezed && now != null && now.atWork) NowLine(now) { sheet = Sheet.Steps(now.turn?.id) }
    chat.queue
      ?.takeIf { !squeezed && (it.messages.isNotEmpty() || it.paused != null && it.goesOn) }
      ?.let { QueueBox(it, chat, label) }
    if (request != null)
      RequestBar(request, label) {
        focusManager.clearFocus()
        folded = false
      }
    if (problem?.kind !in NOTHING_GOES)
      Composer(
        chat,
        agent,
        ComposerActions(
          add = { sheet = Sheet.Add },
          runsWith = { sheet = Sheet.Runs(it) },
          attachText = adding.text,
          typing = { typing = it },
        ),
        focus,
      )
  }
}

/** The keyboard of a phone on its side leaves room for one field and no more. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun isSqueezed(): Boolean =
  WindowInsets.isImeVisible && LocalWindowInfo.current.containerDpSize.height < 480.dp

/** Lets a part take at most `share` of the height there is. */
fun Modifier.atMost(share: Float): Modifier = layout { measurable, constraints ->
  val most =
    if (constraints.hasBoundedHeight) (constraints.maxHeight * share).toInt()
    else Constraints.Infinity
  val placeable =
    measurable.measure(
      constraints.copy(minHeight = minOf(constraints.minHeight, most), maxHeight = most),
    )
  layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}

/** Nothing can be said to the Agent before these are settled. */
private val WHOLE_PAGE =
  setOf(
    ChatProblem.FOLDER_NOT_TRUSTED,
    ChatProblem.NOT_INSTALLED,
    ChatProblem.NOT_SIGNED_IN,
    ChatProblem.TOO_OLD,
  )

/** No message can go anywhere: the conversation is gone, held elsewhere or stuck in between. */
private val NOTHING_GOES =
  setOf(
    ChatProblem.HELD_ELSEWHERE,
    ChatProblem.CONVERSATION_GONE,
    ChatProblem.SWITCH_FAILED,
  )

@Composable
private fun ProblemPage(
  problem: ChatPhase.Problem,
  agent: String,
  folder: String,
  chat: OpenChat,
  ref: PaneRef,
) {
  val stores = LocalStores.current
  val session = stores.session
  val scope = rememberCoroutineScope()
  val needed = problem.needed
  val found = problem.found
  val trust = problem.kind == ChatProblem.FOLDER_NOT_TRUSTED
  Column(
    Modifier.fillMaxSize()
      .verticalScroll(rememberScrollState())
      .navigationBarsPadding()
      .padding(horizontal = 28.dp, vertical = 24.dp)
      .testTag("problem page"),
    verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
    horizontalAlignment = Alignment.CenterHorizontally,
  ) {
    Text(
      when (problem.kind) {
        ChatProblem.FOLDER_NOT_TRUSTED -> stringResource(R.string.trust_title)
        ChatProblem.NOT_INSTALLED -> stringResource(R.string.not_installed, agent)
        ChatProblem.NOT_SIGNED_IN -> stringResource(R.string.not_signed_in, agent)
        else ->
          if (needed != null) stringResource(R.string.too_old, agent, needed)
          else stringResource(R.string.too_old_unknown, agent)
      },
      style = MaterialTheme.typography.headlineSmall.phrased,
      textAlign = TextAlign.Center,
      modifier = Modifier.semantics { heading() },
    )
    if (trust) {
      Text(
        folder,
        style = MaterialTheme.typography.bodyMedium,
        fontFamily = FontFamily.Monospace,
        textAlign = TextAlign.Center,
      )
      Said(stringResource(R.string.trust_hooks))
    } else {
      if (found != null) Said(stringResource(R.string.installed_version, found))
      if (problem.message.isNotBlank()) Said(problem.message.trim())
    }
    Row(
      horizontalArrangement = Arrangement.spacedBy(12.dp),
      modifier = Modifier.widthIn(max = 420.dp).padding(top = 10.dp),
    ) {
      if (trust) {
        FilledTonalButton(
          onClick = { session.closeTerminal(ref) },
          Modifier.weight(1f).heightIn(min = 48.dp),
        ) {
          Text(stringResource(R.string.trust_refuse), textAlign = TextAlign.Center)
        }
        Button(onClick = chat::trustFolder, Modifier.weight(1f).heightIn(min = 48.dp)) {
          Text(stringResource(R.string.trust_accept))
        }
      } else {
        FilledTonalButton(
          onClick = {
            val workspace = session.workspace(ref) ?: return@FilledTonalButton
            scope.launch {
              try {
                val terminal = session.createTerminal(ref.address, workspace.id, null)
                stores.router.path.add(DeviceRoute.Pane(terminal))
              } catch (failure: MobileException) {
                failure.message?.let(stores.alerts::report)
              }
            }
          },
          Modifier.weight(1f).heightIn(min = 48.dp),
        ) {
          Text(stringResource(R.string.open_terminal), textAlign = TextAlign.Center)
        }
        Button(onClick = chat::goOn, Modifier.weight(1f).heightIn(min = 48.dp)) {
          Text(stringResource(R.string.retry))
        }
      }
    }
  }
}

@Composable
private fun Said(text: String) =
  Text(
    text,
    style = MaterialTheme.typography.bodyMedium,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    textAlign = TextAlign.Center,
  )
