package dev.condr.companion.ui.devices

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.chat.SheetTitle
import dev.condr.companion.ui.chat.group.Faces
import uniffi.condr_mobile.TeamChoice
import uniffi.condr_mobile.WorkspaceView

/** The computer's Teams, of which one begins a group chat in `workspace` (ADR 0120). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TeamsSheet(address: String, workspace: WorkspaceView, dismiss: () -> Unit) {
  val stores = LocalStores.current
  val session = stores.session
  val asking = rememberAsking()
  var teams by remember { mutableStateOf<List<TeamChoice>?>(null) }
  val load = { asking.run { teams = session.teams(address) } }
  LaunchedEffect(Unit) { load() }
  ModalBottomSheet(onDismissRequest = dismiss) {
    SheetTitle(stringResource(R.string.new_group_chat)) {
      if (asking.working)
        CircularProgressIndicator(Modifier.padding(12.dp).size(20.dp), strokeWidth = 2.dp)
    }
    asking.error?.let { Problem(it) }
    val offered = teams
    if (offered == null && asking.error != null)
      TextButton(onClick = { load() }, Modifier.padding(horizontal = 12.dp)) {
        Text(stringResource(R.string.retry))
      }
    if (offered?.isEmpty() == true)
      Text(
        stringResource(R.string.no_teams),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(24.dp),
      )
    LazyColumn(Modifier.fillMaxWidth().testTag("teams")) {
      items(offered.orEmpty(), key = { it.name }) { team ->
        ListItem(
          headlineContent = { Text(team.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
          supportingContent = {
            Text(
              team.unfit?.let { stringResource(R.string.team_unfit, it) }
                ?: pluralStringResource(R.plurals.team_members, team.kinds.size, team.kinds.size),
            )
          },
          leadingContent = { Faces(team.kinds, 22.dp) },
          colors = ListItemDefaults.colors(containerColor = Color.Transparent),
          modifier =
            Modifier.alpha(if (team.unfit == null) 1f else 0.38f)
              .clickable(team.unfit == null) {
                asking.run {
                  val ref = session.startGroup(address, workspace.id, team.name)
                  dismiss()
                  stores.router.path.add(DeviceRoute.Pane(ref))
                }
              }
              .padding(horizontal = 8.dp),
        )
      }
      item { Box(Modifier.padding(bottom = 24.dp)) }
    }
  }
}
