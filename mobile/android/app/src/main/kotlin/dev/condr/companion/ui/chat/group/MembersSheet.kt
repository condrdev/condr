package dev.condr.companion.ui.chat.group

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.OpenGroup
import dev.condr.companion.model.needsYou
import dev.condr.companion.ui.agents.AgentAvatar
import dev.condr.companion.ui.chat.SheetTitle
import dev.condr.companion.ui.devices.ConfirmDialog
import dev.condr.companion.ui.devices.destructive
import dev.condr.companion.ui.theme.tint
import uniffi.condr_mobile.GroupMember

/** Who is in the group and at what, and who else could be (ADR 0120). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MembersSheet(group: OpenGroup, open: (GroupMember) -> Unit, dismiss: () -> Unit) {
  var leaving by remember { mutableStateOf<GroupMember?>(null) }
  leaving?.let { member ->
    ConfirmDialog(
      title = stringResource(R.string.remove_member_title, member.name),
      text = stringResource(R.string.remove_member_text, member.agent),
      confirm = stringResource(R.string.remove_member_now),
      dismiss = { leaving = null },
    ) {
      group.removeMember(member.name)
    }
  }
  // Whether all can be stopped is seen at once.
  val whole = rememberModalBottomSheetState(skipPartiallyExpanded = true)
  ModalBottomSheet(onDismissRequest = dismiss, sheetState = whole) {
    SheetTitle(stringResource(R.string.members))
    LazyColumn(Modifier.fillMaxWidth().testTag("members")) {
      items(group.members, key = { it.name }) { member ->
        MemberItem(member, { open(member) }) { leaving = member }
      }
      item { AddMember(group) }
      if (group.busy.isNotEmpty())
        item {
          ListItem(
            headlineContent = {
              Text(stringResource(R.string.stop_all), color = MaterialTheme.colorScheme.error)
            },
            leadingContent = {
              Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
                Icon(
                  painterResource(R.drawable.ic_stop),
                  contentDescription = null,
                  tint = MaterialTheme.colorScheme.error,
                )
              }
            },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier =
              Modifier.clickable {
                group.stop()
                dismiss()
              },
          )
        }
      item { Box(Modifier.padding(bottom = 24.dp)) }
    }
  }
}

@Composable
private fun MemberItem(member: GroupMember, open: () -> Unit, remove: () -> Unit) {
  ListItem(
    headlineContent = {
      Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
          member.name,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
          modifier = Modifier.weight(1f, fill = false),
        )
        if (member.leader)
          Text(
            stringResource(R.string.leader),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 8.dp),
          )
      }
    },
    supportingContent = {
      Text(
        memberText(member),
        color =
          if (member.status.needsYou) member.status.tint
          else MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
      )
    },
    leadingContent = {
      AgentAvatar(
        member.kind,
        member.status,
        40.dp,
        surface = MaterialTheme.colorScheme.surfaceContainerLow,
      )
    },
    trailingContent =
      if (member.leader) null
      else {
        {
          var menu by remember { mutableStateOf(false) }
          IconButton(onClick = { menu = true }) {
            Icon(
              Icons.Filled.MoreVert,
              contentDescription = "${stringResource(R.string.more)}, ${member.name}",
            )
          }
          DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(
              text = { Text(stringResource(R.string.remove_member)) },
              onClick = {
                menu = false
                remove()
              },
              colors = destructive(),
            )
          }
        }
      },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier = Modifier.clickable(onClick = open),
  )
}

/** Another Member, by the Roles of the Team that may have one more. */
@Composable
private fun AddMember(group: OpenGroup) {
  val roles = group.now?.roles.orEmpty()
  var choosing by remember { mutableStateOf(false) }
  Box {
    ListItem(
      headlineContent = { Text(stringResource(R.string.add_member)) },
      supportingContent =
        if (roles.isNotEmpty()) null
        else {
          { Text(stringResource(R.string.members_full, group.members.size)) }
        },
      leadingContent = {
        Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
          Icon(Icons.Filled.Add, contentDescription = null)
        }
      },
      colors = ListItemDefaults.colors(containerColor = Color.Transparent),
      modifier =
        Modifier.clickable(enabled = roles.isNotEmpty()) { choosing = true }
          .alpha(if (roles.isEmpty()) 0.5f else 1f),
    )
    DropdownMenu(
      expanded = choosing,
      onDismissRequest = { choosing = false },
      offset = DpOffset(16.dp, 0.dp),
    ) {
      for (role in roles) DropdownMenuItem(
        text = { Text(role.name) },
        leadingIcon = { MemberMark(role.kind, 20.dp) },
        onClick = {
          choosing = false
          group.addMember(role.name)
        },
      )
    }
  }
}
