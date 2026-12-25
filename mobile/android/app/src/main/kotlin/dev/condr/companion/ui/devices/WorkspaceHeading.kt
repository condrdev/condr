package dev.condr.companion.ui.devices

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.name
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.theme.WorkspaceAvatar
import kotlin.math.roundToInt
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

/**
 * A Workspace's name over its terminals. Its "⋮" and a long press open the same menu (ADR 0112).
 */
@Composable
fun WorkspaceHeading(address: String, workspace: WorkspaceView, path: MutableList<DeviceRoute>) {
  val session = LocalStores.current.session
  var menu by remember { mutableStateOf(false) }
  var starting by remember { mutableStateOf(false) }
  var renaming by remember { mutableStateOf(false) }
  var closing by remember { mutableStateOf(false) }
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(9.dp),
    modifier =
      Modifier.fillMaxWidth()
        .padding(top = 12.dp)
        .combinedClickable(
          onClickLabel = stringResource(R.string.actions),
          onClick = { menu = true },
          onLongClick = { menu = true },
        )
        .padding(start = 16.dp, end = 4.dp),
  ) {
    WorkspaceAvatar(workspace.name)
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(6.dp),
      modifier = Modifier.weight(1f),
    ) {
      Text(
        workspace.name,
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier.weight(1f, fill = false),
      )
      if (workspace.pinned) {
        Icon(
          painterResource(R.drawable.ic_pin),
          contentDescription = stringResource(R.string.pinned),
          tint = MaterialTheme.colorScheme.onSurfaceVariant,
          modifier = Modifier.size(14.dp),
        )
      }
    }
    Box {
      IconButton(onClick = { menu = true }) {
        Icon(
          Icons.Filled.MoreVert,
          contentDescription = stringResource(R.string.workspace_actions, workspace.name),
          tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
      }
      DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
        fun act(action: () -> Unit) = {
          menu = false
          action()
        }
        DropdownMenuItem(
          text = { Text(stringResource(R.string.new_terminal)) },
          leadingIcon = { Icon(painterResource(R.drawable.ic_terminal), null) },
          onClick = act { starting = true },
        )
        if (workspace.takesWorktrees) {
          DropdownMenuItem(
            text = { Text(stringResource(R.string.new_worktree)) },
            leadingIcon = { Icon(painterResource(R.drawable.ic_branch), null) },
            onClick = act { path.add(DeviceRoute.NewWorkspace(address, workspace.id)) },
          )
        }
        HorizontalDivider()
        DropdownMenuItem(
          text = { Text(stringResource(R.string.rename)) },
          leadingIcon = { Icon(Icons.Filled.Edit, null) },
          onClick = act { renaming = true },
        )
        DropdownMenuItem(
          text = { Text(stringResource(if (workspace.pinned) R.string.unpin else R.string.pin)) },
          leadingIcon = { Icon(painterResource(R.drawable.ic_pin), null) },
          onClick = act { session.pinWorkspace(address, workspace.id, !workspace.pinned) },
        )
        HorizontalDivider()
        DropdownMenuItem(
          text = { Text(stringResource(R.string.close_workspace)) },
          leadingIcon = { Icon(Icons.Filled.Close, null) },
          colors = destructive(),
          onClick = act { closing = true },
        )
        if (workspace.managedWorktree) {
          DropdownMenuItem(
            text = { Text(stringResource(R.string.remove_worktree)) },
            leadingIcon = { Icon(Icons.Filled.Delete, null) },
            colors = destructive(),
            onClick = act { path.add(DeviceRoute.RemoveWorktree(address, workspace.id)) },
          )
        }
      }
    }
  }
  if (starting) NewTerminalDialog(address, workspace) { starting = false }
  if (renaming) {
    var name by remember { mutableStateOf(workspace.name) }
    AlertDialog(
      onDismissRequest = { renaming = false },
      title = { Text(stringResource(R.string.rename_title, workspace.name)) },
      text = {
        OutlinedTextField(
          value = name,
          onValueChange = { name = it },
          singleLine = true,
          label = { Text(stringResource(R.string.name)) },
        )
      },
      confirmButton = {
        TextButton(
          enabled = name.isNotBlank(),
          onClick = {
            session.renameWorkspace(address, workspace.id, name)
            renaming = false
          },
        ) {
          Text(stringResource(R.string.rename))
        }
      },
      dismissButton = {
        TextButton(onClick = { renaming = false }) { Text(stringResource(R.string.cancel)) }
      },
    )
  }
  if (closing) {
    ConfirmDialog(
      title = stringResource(R.string.close_title, workspace.name),
      text = stringResource(R.string.close_workspace_text),
      confirm = stringResource(R.string.close_workspace),
      dismiss = { closing = false },
    ) {
      session.closeWorkspace(address, workspace.id)
    }
  }
}

@Composable
private fun destructive() =
  MenuDefaults.itemColors(
    textColor = MaterialTheme.colorScheme.error,
    leadingIconColor = MaterialTheme.colorScheme.error,
  )

@Composable
private fun ConfirmDialog(
  title: String,
  text: String,
  confirm: String,
  dismiss: () -> Unit,
  action: () -> Unit,
) {
  AlertDialog(
    onDismissRequest = dismiss,
    title = { Text(title) },
    text = { Text(text) },
    confirmButton = {
      TextButton(
        onClick = {
          dismiss()
          action()
        },
      ) {
        Text(confirm, color = MaterialTheme.colorScheme.error)
      }
    },
    dismissButton = { TextButton(onClick = dismiss) { Text(stringResource(R.string.cancel)) } },
  )
}

/** Closing it stops an Agent. */
val PaneView.runsAgent: Boolean
  get() = agent != null && !exited

@Composable
fun CloseTerminalItem(close: () -> Unit) {
  DropdownMenuItem(
    text = { Text(stringResource(R.string.close_terminal)) },
    leadingIcon = { Icon(Icons.Filled.Close, null) },
    colors = destructive(),
    onClick = close,
  )
}

/** Asked before a terminal closes with its Agent. */
@Composable
fun CloseTerminalDialog(ref: PaneRef, pane: PaneView, dismiss: () -> Unit) {
  val session = LocalStores.current.session
  ConfirmDialog(
    title = stringResource(R.string.close_title, pane.name),
    text =
      pane.agent?.let { stringResource(R.string.close_agent_text, it.label) }
        ?: stringResource(R.string.close_program_text),
    confirm = stringResource(R.string.close_terminal),
    dismiss = dismiss,
  ) {
    session.closeTerminal(ref)
  }
}

private val ROW = 56.dp

/**
 * A Device's Workspaces alone, to drag by their handles into the order every Client shows. The
 * pinned ones stay first (ADR 0103).
 */
// shortcut: a drag does not scroll the list, add it once people have more Workspaces than a screen.
@Composable
fun WorkspaceOrder(address: String) {
  val session = LocalStores.current.session
  val haptics = LocalHapticFeedback.current
  val row = with(LocalDensity.current) { ROW.toPx() }
  val workspaces = session.workspaces[address] ?: emptyList()
  val pinned = workspaces.count { it.pinned }
  var dragged by remember { mutableStateOf<ULong?>(null) }
  var offset by remember { mutableFloatStateOf(0f) }
  val up = stringResource(R.string.move_up)
  val down = stringResource(R.string.move_down)

  /** The indices a Workspace can take. */
  fun part(workspace: WorkspaceView) =
    if (workspace.pinned) 0 until pinned else pinned until workspaces.size
  val from = workspaces.indexOfFirst { it.id == dragged }
  val to =
    workspaces.getOrNull(from)?.let {
      (from + (offset / row).roundToInt()).coerceIn(part(it).first, part(it).last)
    } ?: from
  Column(Modifier.verticalScroll(rememberScrollState())) {
    workspaces.forEachIndexed { index, workspace ->
      if (pinned > 0 && (index == 0 || index == pinned)) {
        Text(
          stringResource(if (index == 0) R.string.pinned else R.string.others),
          style = MaterialTheme.typography.labelLarge,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
          modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp),
        )
      }
      key(workspace.id) {
        val lifted = workspace.id == dragged
        // The rows between where the dragged one was and will be make room for it.
        val aside =
          when {
            from < 0 || lifted -> 0f
            index in (from + 1)..to -> -row
            index in to until from -> row
            else -> 0f
          }
        val moving by animateFloatAsState(aside, label = "aside")
        val shift = if (lifted) offset else if (dragged == null) 0f else moving
        val move = { target: Int -> session.moveWorkspace(address, workspace.id, target) }
        val drop by
          rememberUpdatedState(
            {
              if (dragged == workspace.id) move(to)
              dragged = null
              offset = 0f
            },
          )
        Surface(
          tonalElevation = if (lifted) 6.dp else 0.dp,
          shadowElevation = if (lifted) 6.dp else 0.dp,
          modifier = Modifier.zIndex(if (lifted) 1f else 0f).graphicsLayer { translationY = shift },
        ) {
          Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            modifier =
              Modifier.fillMaxWidth().height(ROW).padding(start = 16.dp, end = 4.dp).semantics(
                mergeDescendants = true,
              ) {
                customActions = buildList {
                  fun offer(label: String, target: Int) {
                    if (target in part(workspace)) {
                      add(
                        CustomAccessibilityAction(label) {
                          move(target)
                          true
                        },
                      )
                    }
                  }
                  offer(up, index - 1)
                  offer(down, index + 1)
                }
              },
          ) {
            WorkspaceAvatar(workspace.name)
            Text(
              workspace.name,
              style = MaterialTheme.typography.bodyLarge,
              maxLines = 1,
              overflow = TextOverflow.Ellipsis,
              modifier = Modifier.weight(1f),
            )
            Box(
              Modifier.size(48.dp).pointerInput(workspace.id) {
                detectDragGestures(
                  onDragStart = {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    offset = 0f
                    dragged = workspace.id
                  },
                  onDragEnd = { drop() },
                  onDragCancel = {
                    dragged = null
                    offset = 0f
                  },
                ) { change, amount ->
                  change.consume()
                  offset += amount.y
                }
              },
              contentAlignment = Alignment.Center,
            ) {
              Icon(
                Icons.Filled.Menu,
                contentDescription = stringResource(R.string.drag, workspace.name),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
              )
            }
          }
        }
      }
    }
  }
}
