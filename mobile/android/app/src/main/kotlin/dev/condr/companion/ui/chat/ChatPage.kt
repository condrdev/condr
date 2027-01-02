package dev.condr.companion.ui.chat

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.KeyboardArrowDown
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
import androidx.compose.runtime.CompositionLocalProvider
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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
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
import dev.condr.companion.model.name
import dev.condr.companion.model.pane
import dev.condr.companion.ui.HandoverItem
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.PageToasts
import dev.condr.companion.ui.PaneTitle
import dev.condr.companion.ui.agents.AgentMarks
import dev.condr.companion.ui.devices.ClosePaneDialog
import dev.condr.companion.ui.devices.ClosePaneItem
import dev.condr.companion.ui.devices.ConfirmDialog
import dev.condr.companion.ui.devices.runsAgent
import dev.condr.companion.ui.rememberHandover
import dev.condr.companion.ui.theme.phrased
import kotlinx.coroutines.launch
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.ChatEnded
import uniffi.condr_mobile.ChatPhase
import uniffi.condr_mobile.ChatProblem
import uniffi.condr_mobile.DeviceStatus
import uniffi.condr_mobile.DeviceView
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

/** How much of the height a Request or a long message may take from the conversation. */
const val FOOT_SHARE = 0.72f

/** Which sheet stands over the page, a rotation later too. */
private sealed interface Sheet : java.io.Serializable {
  /** The steps of a row. */
  data class Steps(val row: String) : Sheet

  data class Step(val id: String) : Sheet

  /** The to-dos, and the subagents and background tasks at work. */
  data object Now : Sheet

  data class Runs(val at: RunsWith?) : Sheet

  data object Add : Sheet
}

/**
 * Opens the Chat or group chat for as long as it or a page of its own is on screen, a rotation
 * included.
 */
@Composable
fun HoldChat(ref: PaneRef) {
  val stores = LocalStores.current
  val activity = LocalActivity.current
  val router = stores.router
  DisposableEffect(ref) {
    onDispose {
      val stays =
        activity?.isChangingConfigurations == true ||
          router.path.lastOrNull()?.pane == ref &&
            stores.session.pane(ref)?.let { it.chat || it.group } == true
      if (!stays) stores.session.leaveChat(ref)
    }
  }
  // A page over it may go again before this one has left the screen.
  val onTop = router.path.lastOrNull()?.pane == ref
  LaunchedEffect(ref, onTop) { if (onTop) stores.session.showChat(ref) }
}

/** A Pane's Chat (ADR 0115): the conversation, and at the bottom all that is done in it. */
@Composable
fun ChatPage(ref: PaneRef) =
  KnownPane(ref) { pane, workspace, device ->
    val session = LocalStores.current.session
    val chat = session.chat?.takeIf { it.ref == ref }
    val handOver = rememberHandover(ref, pane)
    var closing by remember { mutableStateOf(false) }
    if (closing) ClosePaneDialog(ref, pane) { closing = false }
    RoomScaffold(
      ref,
      stringResource(R.string.chat_not_loaded),
      title = { PaneTitle(pane, workspace, device, updating = chat?.now?.updating == true) },
      // A Member's goes with its group chat, and stays one (ADR 0120).
      menu =
        if (pane.memberOf != null) null
        else {
          { dismiss ->
            if (chat?.now?.handsOver == true)
              HandoverItem(toChat = false) {
                dismiss()
                handOver()
              }
            ClosePaneItem(pane) {
              dismiss()
              if (pane.runsAgent) closing = true else session.closeTerminal(ref)
            }
          }
        },
    ) {
      chat?.let { ChatBody(it, pane, workspace, handOver) }
    }
  }

/**
 * Holds what `ref` has open for its page, which goes once the Pane is closed or its computer
 * forgotten, as a terminal's does (ADR 0047).
 */
@Composable
fun KnownPane(
  ref: PaneRef,
  page: @Composable (PaneView, WorkspaceView, DeviceView) -> Unit,
) {
  val stores = LocalStores.current
  val session = stores.session
  val pane = session.pane(ref)
  val device = session.device(ref.address)
  val workspace = session.workspace(ref)
  if (pane == null || device == null || workspace == null) {
    LaunchedEffect(device?.connected) { if (device?.connected == true) stores.router.close(ref) }
    Box(Modifier.fillMaxSize())
    return
  }
  HoldChat(ref)
  CompositionLocalProvider(LocalUriHandler provides rememberLinks(ref)) {
    page(pane, workspace, device)
  }
}

/** Opens what a text links to: the Chat of a Member it names, and all else as elsewhere. */
@Composable
private fun rememberLinks(ref: PaneRef): UriHandler {
  val stores = LocalStores.current
  val elsewhere = LocalUriHandler.current
  return remember(ref, elsewhere) {
    object : UriHandler {
      override fun openUri(uri: String) {
        if (!uri.startsWith(MEMBER_LINK)) return elsewhere.openUri(uri)
        val name = uri.removePrefix(MEMBER_LINK)
        val member = stores.session.group?.members?.firstOrNull { it.name == name } ?: return
        val chat = PaneRef(ref.address, member.pane)
        if (chat != ref) stores.router.path.add(DeviceRoute.Pane(chat))
      }
    }
  }
}

/** The page of a Chat or a group chat: its title and menu, and why it could not be opened. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RoomScaffold(
  ref: PaneRef,
  /** Said of one that could not be. */
  notLoaded: String,
  title: @Composable () -> Unit,
  menu: (@Composable ColumnScope.(dismiss: () -> Unit) -> Unit)?,
  body: @Composable ColumnScope.() -> Unit,
) {
  val stores = LocalStores.current
  val session = stores.session
  val squeezed = isSqueezed()
  Scaffold(
    topBar = {
      if (squeezed) return@Scaffold
      TopAppBar(
        navigationIcon = {
          IconButton(onClick = { stores.router.path.removeLastOrNull() }) {
            Icon(
              Icons.AutoMirrored.Filled.ArrowBack,
              contentDescription = stringResource(R.string.back),
            )
          }
        },
        title = title,
        actions = {
          if (menu == null) return@TopAppBar
          var open by remember { mutableStateOf(false) }
          IconButton(onClick = { open = true }) {
            Icon(Icons.Filled.MoreVert, contentDescription = stringResource(R.string.more))
          }
          DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            menu { open = false }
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
      val problem = session.chatProblem
      if (problem == null || session.room(ref) != null) body()
      else {
        Column(Modifier.padding(horizontal = 12.dp)) {
          NotLoaded(notLoaded, problem, ref) { session.showChat(ref) }
        }
        Spacer(Modifier.weight(1f))
        PageToasts()
        Spacer(Modifier.navigationBarsPadding())
      }
    }
  }
}

/** `title`, and why the computer does not show what `ref` has, or no longer. */
@Composable
fun NotLoaded(title: String, reason: ChatEnded, ref: PaneRef, again: () -> Unit) {
  val device = LocalStores.current.session.device(ref.address)?.label.orEmpty()
  val detail =
    when (reason) {
      is ChatEnded.Unsupported -> stringResource(R.string.update_condr_first, device)
      is ChatEnded.Failed -> reason.v1
    }
  FootProblem(title, detail) {
    TextButton(onClick = again) { Text(stringResource(R.string.retry)) }
  }
}

/** The connection was lost, and nothing here goes on before the computer is reached again. */
@Composable
fun CannotReach(device: String, reason: String) {
  val session = LocalStores.current.session
  FootProblem(stringResource(R.string.cannot_reach, device), reason) {
    TextButton(onClick = session::resume) { Text(stringResource(R.string.try_again)) }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.ChatBody(
  chat: OpenChat,
  pane: PaneView,
  workspace: WorkspaceView,
  handOver: () -> Unit,
) {
  val stores = LocalStores.current
  val session = stores.session
  val path = stores.router.path
  val ref = chat.ref
  val agent = pane.agent
  val label = agent?.label.orEmpty()
  val member = pane.memberOf != null
  val device = session.device(ref.address)
  val computer = device?.label.orEmpty()
  val unreached = (device?.status as? DeviceStatus.Failed)?.reason
  val now = chat.now
  val adding = rememberAdding(chat)
  val focus = remember { FocusRequester() }
  val focusManager = LocalFocusManager.current
  /** A field of the composer or of a Request has the keyboard. */
  var typing by remember { mutableStateOf(false) }
  var sheet by rememberSaveable { mutableStateOf<Sheet?>(null) }

  when (val open = sheet) {
    is Sheet.Steps -> StepsSheet(chat, { sheet = null }) { Steps(chat, open.row, it) }
    is Sheet.Step -> StepsSheet(chat, { sheet = null }, open.id) {}
    is Sheet.Now -> StepsSheet(chat, { sheet = null }) { Now(chat, it) }
    is Sheet.Runs ->
      RunsWithSheet(chat, agent, open.at, swaps = now?.empty == true && !member) { sheet = null }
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
  chat.viewing?.let { ImageViewer(it, chat) { chat.viewing = null } }
  chat.writing.edit?.let { edit ->
    edit.ends?.let { running ->
      ConfirmDialog(
        title = stringResource(R.string.edit_send_title),
        text = stringResource(R.string.handover_ends_chat, running),
        confirm = stringResource(R.string.send),
        dismiss = { edit.ends = null },
      ) {
        chat.sendEdited(endOthers = true)
      }
    }
  }

  val problem = now?.phase as? ChatPhase.Problem
  if (problem != null && problem.fillsPage) {
    val agents = Sheet.Runs(RunsWith.AGENT)
    // Another Agent, chosen in a sheet, might ask for the folder first.
    LaunchedEffect(problem.kind) { if (sheet != agents) sheet = null }
    Box(Modifier.weight(1f)) {
      ProblemPage(problem, agent, pane.directory ?: workspace.root, chat, member) { sheet = agents }
    }
    PageToasts()
    if (unreached != null)
      Column(Modifier.padding(horizontal = 12.dp)) { CannotReach(computer, unreached) }
    Spacer(Modifier.navigationBarsPadding())
    return
  }
  Box(Modifier.weight(1f).fillMaxWidth()) {
    when {
      now == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
      now.empty && chat.conversation.rows.isEmpty() && chat.writing.sending.isEmpty() ->
        Text(
          stringResource(R.string.chat_empty, if (member) pane.name else label),
          style = MaterialTheme.typography.headlineSmall.phrased,
          textAlign = TextAlign.Center,
          modifier = Modifier.align(Alignment.Center).padding(32.dp).semantics { heading() },
        )
      else ->
        ConversationList(
          chat,
          label,
          steps = remember(chat) { { row -> sheet = Sheet.Steps(row) } },
          step = remember(chat) { { id -> sheet = Sheet.Step(id) } },
          file =
            remember(chat) { { turn, file -> path.add(DeviceRoute.ChatFile(ref, turn, file)) } },
          select = remember(chat) { { row -> path.add(DeviceRoute.ChatText(ref, row)) } },
          Modifier.fillMaxSize(),
        )
    }
  }
  val request = chat.requests.firstOrNull()
  val more = chat.requests.size - 1
  // One that comes while something is written waits as a line, so that no tap meant for a key
  // answers it.
  val keyboard = WindowInsets.isImeVisible
  var folded by rememberSaveable(request?.id) { mutableStateOf(typing && keyboard) }
  PageToasts()
  val squeezed = isSqueezed()
  val problems: @Composable () -> Unit = {
    if (unreached != null) CannotReach(computer, unreached)
    now?.ended?.let { reason ->
      NotLoaded(stringResource(R.string.chat_not_loaded), reason, ref) { session.openAgain(ref) }
    }
    if (problem != null && unreached == null)
      ProblemLine(problem, chat, label, handOver) {
        path.add(DeviceRoute.Pane(PaneRef(ref.address, it)))
      }
  }
  Column(Modifier.onFocusChanged { typing = it.hasFocus }) {
    // What is edited goes before what the Agent asks, which it takes along.
    if (request != null && !folded && !chat.goesBack) {
      if (!squeezed) Column(Modifier.padding(horizontal = 12.dp)) { problems() }
      RequestDock(request, chat, label, fold = { folded = true }) { MoreWait(more) }
      return@Column
    }
    Column(
      Modifier.navigationBarsPadding()
        .imePadding()
        .atMost(if (squeezed) 1f else FOOT_SHARE)
        .padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
    ) {
      problems()
      val atWork = now?.let { it.todo + it.subagents + it.background }.orEmpty()
      if (!squeezed && now != null && atWork.isNotEmpty()) NowTags(now) { sheet = Sheet.Now }
      if (!squeezed) QueueBox(chat, label)
      if (request != null && !chat.goesBack)
        RequestBar(request, more, label) {
          focusManager.clearFocus()
          folded = false
        }
      if (chat.canWrite)
        Composer(
          chat,
          agent,
          ComposerActions(
            add = { sheet = Sheet.Add },
            runsWith = { sheet = Sheet.Runs(it) },
            attachText = adding.text,
          ),
          focus,
          member = pane.name.takeIf { member },
        )
    }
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

@Composable
private fun ProblemPage(
  problem: ChatPhase.Problem,
  agent: AgentView?,
  folder: String,
  chat: OpenChat,
  /** It is a Member's, which closes with its group chat and keeps its Agent. */
  member: Boolean,
  chooseAgent: () -> Unit,
) {
  val ref = chat.ref
  val label = agent?.label.orEmpty()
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
        ChatProblem.NOT_INSTALLED -> stringResource(R.string.not_installed, label)
        ChatProblem.NOT_SIGNED_IN -> stringResource(R.string.not_signed_in, label)
        else ->
          if (needed != null) stringResource(R.string.too_old, label, needed)
          else stringResource(R.string.too_old_unknown, label)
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
        if (!member)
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
    // Another Agent may know the folder, or be here.
    if (chat.now?.empty == true && !member)
      TextButton(onClick = chooseAgent, Modifier.heightIn(min = 48.dp).testTag("agent")) {
        Icon(
          painterResource(AgentMarks.resource(agent?.kind) ?: R.drawable.ic_chat),
          contentDescription = null,
          modifier = Modifier.size(20.dp),
        )
        Text(
          label.ifEmpty { stringResource(R.string.agent) },
          modifier = Modifier.padding(start = 10.dp, end = 4.dp),
        )
        Icon(Icons.Filled.KeyboardArrowDown, contentDescription = null, Modifier.size(18.dp))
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
