package dev.condr.companion.ui.devices

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.ui.LocalStores
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.WorktreeRemoval

/** Remove Worktree: everything that goes with it first, then one red button (ADR 0085). */
@Composable
fun RemoveWorktreePage(route: DeviceRoute.RemoveWorktree) {
  val stores = LocalStores.current
  val session = stores.session
  val asking = rememberAsking()
  val workspace = session.workspaces[route.address]?.firstOrNull { it.id == route.workspace }
  var removal by remember { mutableStateOf<WorktreeRemoval?>(null) }
  var problem by remember { mutableStateOf<String?>(null) }
  var deleteBranch by remember { mutableStateOf(false) }
  var teardownFailed by remember { mutableStateOf(false) }
  LaunchedEffect(route) {
    try {
      val loaded = session.worktreeRemoval(route.address, route.workspace)
      deleteBranch = loaded.unmerged == 0u
      removal = loaded
    } catch (failure: MobileException) {
      problem = failure.message
    }
  }

  suspend fun remove(skipTeardown: Boolean) {
    val shown = removal ?: return
    try {
      session.removeWorktree(
        route.address,
        route.workspace,
        shown,
        deleteBranch,
        skipTeardown,
      )
    } catch (failure: MobileException.TeardownFailed) {
      teardownFailed = true
      throw failure
    }
    stores.router.path.remove(route)
  }

  AskingPage(
    title = stringResource(R.string.remove_worktree),
    subtitle = workspace?.name,
    confirm =
      stringResource(
        if ((removal?.changeCount ?: 0u) > 0u) R.string.remove_anyway else R.string.remove,
      ),
    ready = removal != null,
    asking = asking,
    close = { stores.router.path.remove(route) },
    action = { remove(skipTeardown = false) },
    destructive = true,
  ) {
    problem?.let { Problem(it) }
    val shown = removal
    if (shown == null) {
      if (problem == null) CircularProgressIndicator(Modifier.padding(16.dp))
      return@AskingPage
    }
    Code(shown.folder)
    val agents = workspace?.panes?.count { it.runsAgent } ?: 0
    if (agents > 0) Head(pluralStringResource(R.plurals.agents_stopped, agents, agents))
    if (shown.changeCount > 0u) {
      val lost = shown.changeCount.toInt()
      Head(pluralStringResource(R.plurals.files_lost, lost, lost))
      for (change in shown.changes) Code(change)
      val more = lost - shown.changes.size
      if (more > 0) Note(stringResource(R.string.and_more, more))
    }
    shown.branch?.let { branch ->
      ListItem(
        headlineContent = { Text(stringResource(R.string.delete_branch)) },
        supportingContent = {
          Text(
            branch,
            style = MaterialTheme.typography.bodySmall,
            fontFamily = FontFamily.Monospace,
          )
        },
        trailingContent = { Switch(checked = deleteBranch, onCheckedChange = null) },
        modifier = Modifier.padding(top = 12.dp).clickable { deleteBranch = !deleteBranch },
      )
      val unmerged = shown.unmerged?.toInt()
      if (unmerged == null) Note(stringResource(R.string.unmerged_unknown))
      else if (unmerged > 0) Note(pluralStringResource(R.plurals.unmerged, unmerged, unmerged))
    }
    shown.teardown?.let { teardown ->
      Head(stringResource(R.string.teardown))
      Code(teardown)
      if (!shown.teardownApproved) Note(stringResource(R.string.teardown_unapproved))
      if (teardownFailed) {
        TextButton(
          enabled = !asking.working,
          onClick = { asking.run { remove(skipTeardown = true) } },
          modifier = Modifier.padding(horizontal = 4.dp),
        ) {
          Text(
            stringResource(R.string.remove_without_teardown),
            color = MaterialTheme.colorScheme.error,
          )
        }
      }
    }
  }
}

@Composable
private fun Head(text: String) {
  Text(
    text,
    style = MaterialTheme.typography.titleSmall,
    modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 4.dp),
  )
}

@Composable
private fun Code(text: String) {
  Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    fontFamily = FontFamily.Monospace,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp),
  )
}

@Composable
private fun Note(text: String) {
  Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
  )
}
