package dev.condr.companion.ui.chat.group

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.OpenGroup
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.completing
import dev.condr.companion.model.name
import dev.condr.companion.model.needsYou
import dev.condr.companion.model.paused
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.PageToasts
import dev.condr.companion.ui.agents.AgentAvatar
import dev.condr.companion.ui.agents.AgentMarks
import dev.condr.companion.ui.chat.AddSheet
import dev.condr.companion.ui.chat.CannotReach
import dev.condr.companion.ui.chat.ComposerActions
import dev.condr.companion.ui.chat.FOOT_SHARE
import dev.condr.companion.ui.chat.ImageViewer
import dev.condr.companion.ui.chat.KnownPane
import dev.condr.companion.ui.chat.NotLoaded
import dev.condr.companion.ui.chat.RequestBar
import dev.condr.companion.ui.chat.RoomScaffold
import dev.condr.companion.ui.chat.atMost
import dev.condr.companion.ui.chat.isSqueezed
import dev.condr.companion.ui.chat.rememberAdding
import dev.condr.companion.ui.devices.ClosePaneDialog
import dev.condr.companion.ui.devices.ClosePaneItem
import dev.condr.companion.ui.opensLabel
import dev.condr.companion.ui.theme.StatusGlyph
import dev.condr.companion.ui.theme.phrased
import dev.condr.companion.ui.theme.tint
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.DeviceStatus
import uniffi.condr_mobile.GroupMember
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

/** Which sheet stands over the page, a rotation later too. */
private enum class Sheet {
  MEMBERS,
  ADD,
}

/** A Team at work in one conversation (ADR 0120), and at the bottom all that is done in it. */
@Composable
fun GroupPage(ref: PaneRef) =
  KnownPane(ref) { pane, workspace, _ ->
    val session = LocalStores.current.session
    val group = session.group?.takeIf { it.ref == ref }
    var sheet by rememberSaveable { mutableStateOf<Sheet?>(null) }
    var closing by remember { mutableStateOf(false) }
    if (closing) ClosePaneDialog(ref, pane) { closing = false }
    RoomScaffold(
      ref,
      stringResource(R.string.group_not_loaded),
      title = { GroupTitle(pane, group) { sheet = Sheet.MEMBERS } },
      menu = { dismiss ->
        ClosePaneItem(pane) {
          dismiss()
          closing = true
        }
      },
    ) {
      group?.let { GroupBody(it, pane, workspace, sheet) { next -> sheet = next } }
    }
  }

/** Who is in it, its Team, and how it is, which opens its Members. */
@Composable
private fun GroupTitle(pane: PaneView, group: OpenGroup?, members: () -> Unit) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(9.dp),
    modifier =
      Modifier.clip(RoundedCornerShape(12.dp))
        .clickable(
          onClickLabel = stringResource(R.string.members),
          role = Role.Button,
          onClick = members,
        )
        .heightIn(min = 48.dp)
        .testTag("group title"),
  ) {
    Faces(group?.members.orEmpty().map { it.kind }, 18.dp)
    Column {
      Text(
        pane.name,
        style = MaterialTheme.typography.titleSmall,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
      )
      Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
      ) {
        if (group == null || group.updating) {
          CircularProgressIndicator(Modifier.size(9.dp), strokeWidth = 1.5.dp)
          Text(
            stringResource(R.string.updating),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
          )
        } else {
          val (status, says) = groupStatus(pane)
          StatusGlyph(status, 6.dp, ripple = true)
          Text(
            says,
            style = MaterialTheme.typography.labelSmall,
            fontWeight = if (status.needsYou) FontWeight.SemiBold else FontWeight.Medium,
            color =
              if (status.needsYou) status.tint else MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
          )
        }
      }
    }
  }
}

/** How the group is, as the lists say it too: the Server knows which failure still counts. */
@Composable
private fun groupStatus(pane: PaneView): Pair<AgentStatus, String> {
  val status = pane.agent?.status
  val member = pane.agent?.detail.orEmpty().substringBefore(": ")
  return when {
    pane.paused -> AgentStatus.BLOCKED to stringResource(R.string.group_paused)
    status == AgentStatus.BLOCKED ->
      status to "$member · ${stringResource(R.string.member_blocked)}"
    status == AgentStatus.ERROR -> status to "$member · ${stringResource(R.string.member_failed)}"
    pane.atWork.isNotEmpty() -> AgentStatus.WORKING to atWorkText(pane.atWork)
    else -> AgentStatus.IDLE to stringResource(R.string.group_idle)
  }
}

/** The marks of the first of those in a group, one partly over the other. */
@Composable
fun Faces(kinds: List<String>, side: Dp) {
  Row(horizontalArrangement = Arrangement.spacedBy(-side * 0.16f)) {
    for (kind in kinds.take(3)) Box(
      Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape)
        .padding(side * 0.14f),
    ) {
      MemberMark(kind, side * 0.9f)
    }
  }
}

@Composable
fun MemberMark(kind: String?, side: Dp) =
  Icon(
    painterResource(AgentMarks.resource(kind) ?: R.drawable.ic_subagent),
    contentDescription = null,
    tint = MaterialTheme.colorScheme.onSurface,
    modifier = Modifier.size(side),
  )

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.GroupBody(
  group: OpenGroup,
  pane: PaneView,
  workspace: WorkspaceView,
  sheet: Sheet?,
  open: (Sheet?) -> Unit,
) {
  val stores = LocalStores.current
  val session = stores.session
  val path = stores.router.path
  val ref = group.ref
  val now = group.now
  val device = session.device(ref.address)
  val unreached = (device?.status as? DeviceStatus.Failed)?.reason
  val adding = rememberAdding(group)
  val focus = remember { FocusRequester() }
  val focusManager = LocalFocusManager.current
  /** A field of the composer or of a Request has the keyboard. */
  var typing by remember { mutableStateOf(false) }
  val openMember: (ULong) -> Unit =
    remember(group, path) {
      { member ->
        val chat = PaneRef(ref.address, member)
        if (session.pane(chat) != null) path.add(DeviceRoute.Pane(chat))
      }
    }

  when (sheet) {
    Sheet.MEMBERS ->
      MembersSheet(
        group,
        open = { member ->
          open(null)
          openMember(member.pane)
        },
      ) {
        open(null)
      }
    Sheet.ADD -> AddSheet(adding, commands = null) { open(null) }
    null -> {}
  }
  group.viewing?.let { ImageViewer(it, group) { group.viewing = null } }

  val asked = group.asked
  /** The one on show, of those that wait. */
  var turnedTo by rememberSaveable { mutableStateOf<String?>(null) }
  val at = maxOf(0, asked.indexOfFirst { it.key == turnedTo })
  val shown = asked.getOrNull(at)
  // It stays until it is answered, whatever sorts before it meanwhile.
  LaunchedEffect(shown?.key, group.knowsAsked) { if (group.knowsAsked) turnedTo = shown?.key }
  // One that comes while something is written waits as a line, so that no tap meant for a key
  // answers it.
  val keyboard = WindowInsets.isImeVisible
  var folded by rememberSaveable(shown?.key) { mutableStateOf(typing && keyboard) }
  /** One was chosen to answer: the composer comes back and has the keyboard. */
  var replying by remember { mutableStateOf(false) }
  if (replying)
    LaunchedEffect(Unit) {
      focus.requestFocus()
      replying = false
    }

  val rows = group.conversation.rows
  Box(Modifier.weight(1f).fillMaxWidth()) {
    when {
      now == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
      rows.isEmpty() && group.writing.sending.all { it.queues } && now.members.isNotEmpty() ->
        Crew(pane.name, now.members, ref, Modifier.align(Alignment.Center), openMember)
      else ->
        GroupList(
          group,
          open = openMember,
          openAll = { open(Sheet.MEMBERS) },
          select = remember(group) { { row -> path.add(DeviceRoute.ChatText(ref, row)) } },
          reply = {
            group.reply(it)
            folded = true
            replying = true
          },
          Modifier.fillMaxSize(),
        )
    }
  }

  PageToasts()
  val squeezed = isSqueezed()
  val problems: @Composable () -> Unit = {
    if (unreached != null) CannotReach(device.label, unreached)
    now?.ended?.let { reason ->
      NotLoaded(stringResource(R.string.group_not_loaded), reason, ref) { session.openAgain(ref) }
    }
  }
  Column(Modifier.onFocusChanged { typing = it.hasFocus }) {
    if (shown != null && !folded) {
      if (!squeezed) Column(Modifier.padding(horizontal = 12.dp)) { problems() }
      key(shown.key) {
        AskedDock(shown, pane.directory ?: workspace.root, at, asked.size, { folded = true }) {
          turnedTo = asked[it].key
        }
      }
      return@Column
    }
    Column(
      Modifier.navigationBarsPadding()
        .imePadding()
        .atMost(if (squeezed) 1f else FOOT_SHARE)
        .padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
    ) {
      problems()
      val typed = group.writing.typed
      val naming =
        completing(typed.text, typed.selection.end)?.takeIf {
          it.sign == '@' && typed.selection.collapsed
        }
      if (!squeezed) {
        GroupQueue(group)
      }
      if (shown != null)
        RequestBar(shown, asked.size - 1) {
          focusManager.clearFocus()
          folded = false
        }
      GroupComposer(
        group,
        naming,
        ComposerActions(add = { open(Sheet.ADD) }, runsWith = {}, attachText = adding.text),
        focus,
      )
    }
  }
}

/** Who is in a group in which nothing was said yet. */
@Composable
private fun Crew(
  team: String,
  members: List<GroupMember>,
  ref: PaneRef,
  modifier: Modifier,
  open: (ULong) -> Unit,
) {
  Column(
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(20.dp),
    modifier = modifier.padding(24.dp).testTag("crew"),
  ) {
    Text(
      team,
      style = MaterialTheme.typography.headlineSmall.phrased,
      fontWeight = FontWeight.SemiBold,
      textAlign = TextAlign.Center,
      modifier = Modifier.semantics { heading() },
    )
    FlowRow(
      horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
      verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      for (member in members) Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
        modifier =
          Modifier.clip(RoundedCornerShape(16.dp))
            .clickable(onClickLabel = opensLabel(PaneRef(ref.address, member.pane))) {
              open(member.pane)
            }
            .widthIn(min = 72.dp, max = 120.dp)
            .padding(8.dp),
      ) {
        AgentAvatar(member.kind, member.status, 44.dp)
        Text(
          member.name,
          style = MaterialTheme.typography.labelLarge,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
        )
      }
    }
  }
}
