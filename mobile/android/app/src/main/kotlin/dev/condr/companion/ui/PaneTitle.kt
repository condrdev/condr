package dev.condr.companion.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.PaneRef
import dev.condr.companion.model.name
import dev.condr.companion.model.needsYou
import dev.condr.companion.model.place
import dev.condr.companion.model.title
import dev.condr.companion.ui.agents.mark
import dev.condr.companion.ui.theme.StatusGlyph
import dev.condr.companion.ui.theme.tint
import uniffi.condr_mobile.DeviceView
import uniffi.condr_mobile.PaneView
import uniffi.condr_mobile.WorkspaceView

/** The head of a Pane's page: its Agent's mark, its name, the Agent's state and where it is. */
@Composable
fun PaneTitle(
  pane: PaneView,
  workspace: WorkspaceView,
  device: DeviceView,
  /** What is shown is not yet all there is (ADR 0115). */
  updating: Boolean = false,
) {
  val agent = pane.agent
  val session = LocalStores.current.session
  // What a Member is at, its group chat says (ADR 0120).
  val team = pane.memberOf?.let { session.pane(PaneRef(device.address, it))?.name }
  Row(
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(9.dp),
    modifier = Modifier.semantics(mergeDescendants = true) {},
  ) {
    Icon(
      painterResource(pane.mark),
      contentDescription = null,
      modifier = Modifier.size(18.dp),
    )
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
        if (updating) {
          CircularProgressIndicator(Modifier.size(9.dp), strokeWidth = 1.5.dp)
          Text(
            stringResource(R.string.updating),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
          )
        } else if (agent != null && team == null) {
          StatusGlyph(agent.status, 6.dp, ripple = true)
          Text(
            stringResource(agent.status.title),
            style = MaterialTheme.typography.labelSmall,
            fontWeight = if (agent.status.needsYou) FontWeight.SemiBold else FontWeight.Medium,
            color =
              if (agent.status.needsYou) agent.status.tint
              else MaterialTheme.colorScheme.onSurfaceVariant,
          )
        }
        if (updating || agent != null && team == null)
          Text(
            "·",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.outline,
          )
        Text(
          if (team == null) place(workspace.name, device.label)
          else listOfNotNull(agent?.label, team).joinToString(" · "),
          style = MaterialTheme.typography.labelSmall,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
        )
      }
    }
  }
}
