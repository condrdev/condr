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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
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
    title = "Remove worktree",
    subtitle = workspace?.name,
    confirm = if ((removal?.changeCount ?: 0u) > 0u) "Remove anyway" else "Remove",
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
    if (agents > 0) Head("${counted(agents, "running agent")} will be stopped")
    if (shown.changeCount > 0u) {
      Head("${counted(shown.changeCount.toInt(), "uncommitted file")} will be lost")
      for (change in shown.changes) Code(change)
      val more = shown.changeCount.toInt() - shown.changes.size
      if (more > 0) Note("And $more more")
    }
    shown.branch?.let { branch ->
      ListItem(
        headlineContent = { Text("Delete branch") },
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
      if (unmerged == null) Note("Its commits could not be compared with another branch.")
      else if (unmerged > 0) Note("${counted(unmerged, "commit")} on no other branch.")
    }
    shown.teardown?.let { teardown ->
      Head("Teardown")
      Code(teardown)
      if (!shown.teardownApproved) Note("It has not run before; removing approves it.")
      if (teardownFailed) {
        TextButton(
          enabled = !asking.working,
          onClick = { asking.run { remove(skipTeardown = true) } },
          modifier = Modifier.padding(horizontal = 4.dp),
        ) {
          Text("Remove without the teardown", color = MaterialTheme.colorScheme.error)
        }
      }
    }
  }
}

private fun counted(count: Int, noun: String) = if (count == 1) "1 $noun" else "$count ${noun}s"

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
