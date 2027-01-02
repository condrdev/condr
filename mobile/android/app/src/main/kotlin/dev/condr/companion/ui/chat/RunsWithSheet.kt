package dev.condr.companion.ui.chat

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.OpenChat
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.agents.AgentMarks
import dev.condr.companion.ui.theme.tint
import uniffi.condr_mobile.AgentChoice
import uniffi.condr_mobile.AgentStatus
import uniffi.condr_mobile.AgentView
import uniffi.condr_mobile.ChatContext
import uniffi.condr_mobile.MobileException

/** What a Chat runs with, each chosen on a page of its own in the sheet. */
enum class RunsWith(@get:StringRes val label: Int) {
  AGENT(R.string.agent),
  MODEL(R.string.model),
  EFFORT(R.string.effort),
  MODE(R.string.mode),
}

private class Choice(
  val label: String,
  val detail: String?,
  val chosen: Boolean,
  val mark: String? = null,
  val pick: () -> Unit,
)

/**
 * The Agent, while nothing was sent yet, its model, effort, Fast mode, Ultracode and mode, and how
 * full its context is (ADR 0115). `at` opens one of them at once.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RunsWithSheet(
  chat: OpenChat,
  agent: AgentView?,
  at: RunsWith?,
  /** Another Agent can take its place. */
  swaps: Boolean,
  dismiss: () -> Unit,
) {
  val stores = LocalStores.current
  var page by rememberSaveable { mutableStateOf(at) }
  var agents by remember { mutableStateOf<List<AgentChoice>>(emptyList()) }
  val now = chat.now
  val offer = chat.offer
  LaunchedEffect(swaps) {
    if (!swaps) return@LaunchedEffect
    agents =
      try {
        stores.session.agentsToStart(chat.ref.address).filter { it.chat }
      } catch (_: MobileException) {
        emptyList()
      }
  }
  val choices =
    RunsWith.entries.associateWith { which ->
      when (which) {
        RunsWith.AGENT ->
          if (!swaps) emptyList()
          else
            agents.map {
              Choice(it.label, null, it.kind == agent?.kind, it.kind) {
                chat.setAgent(it.kind)
                stores.preferences.lastAgent = it.kind
              }
            }
        RunsWith.MODEL ->
          offer?.models.orEmpty().map {
            Choice(it.label, it.description, it.id == now?.model) { chat.setModel(it.id) }
          }
        RunsWith.EFFORT ->
          chat.model?.efforts.orEmpty().map {
            Choice(it.label, it.description, it.id == now?.effort) { chat.setEffort(it.id) }
          }
        RunsWith.MODE ->
          offer?.modes.orEmpty().map {
            Choice(it.label, it.description, it.id == now?.mode) { chat.setMode(it.id) }
          }
      }
    }
  ModalBottomSheet(onDismissRequest = dismiss) {
    val open = page
    if (open != null) {
      if (at == null) BackHandler { page = null }
      SheetTitle(stringResource(open.label), if (at == null) ({ page = null }) else null)
      LazyColumn(Modifier.padding(bottom = 24.dp).testTag("choices")) {
        items(choices.getValue(open)) { choice ->
          ChoiceItem(choice) {
            choice.pick()
            if (at == null) page = null else dismiss()
          }
        }
      }
      return@ModalBottomSheet
    }
    SheetTitle(agent?.label.orEmpty())
    for ((which, offered) in choices) {
      // One Agent alone is no choice.
      if (offered.size > if (which == RunsWith.AGENT) 1 else 0)
        SheetRow(stringResource(which.label), offered.firstOrNull { it.chosen }?.label.orEmpty()) {
          page = which
        }
      if (which == RunsWith.EFFORT) Switches(chat)
    }
    now?.context?.let { context ->
      ContextRow(context, compacts = offer?.compacts == true && !now.updating) {
        chat.command("/compact")
        dismiss()
      }
    }
    Box(Modifier.padding(bottom = 24.dp))
  }
}

/** Fast mode and Ultracode, where the model and the Agent have them. */
@Composable
private fun Switches(chat: OpenChat) {
  chat.model?.fast?.let { fast ->
    // The Agent's own words, where it has any.
    val detail = fast.description?.takeIf { it.isNotBlank() } ?: stringResource(R.string.fast_hint)
    SwitchRow(stringResource(R.string.fast), detail, chat.now?.fast == true, chat::setFast)
  }
  if (chat.offer?.ultracode == true)
    SwitchRow(
      stringResource(R.string.ultracode),
      stringResource(R.string.ultracode_hint),
      chat.now?.ultracode == true,
      chat::setUltracode,
    )
}

@Composable
private fun SwitchRow(label: String, detail: String, on: Boolean, set: (Boolean) -> Unit) {
  ListItem(
    headlineContent = { Text(label) },
    supportingContent = { Text(detail) },
    trailingContent = { Switch(checked = on, onCheckedChange = null) },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier =
      Modifier.toggleable(value = on, role = Role.Switch, onValueChange = set)
        .padding(horizontal = 8.dp),
  )
}

@Composable
private fun ChoiceItem(choice: Choice, pick: () -> Unit) {
  ListItem(
    headlineContent = { Text(choice.label) },
    supportingContent = choice.detail?.takeIf { it.isNotBlank() }?.let { { Text(it) } },
    leadingContent =
      choice.mark?.let { kind ->
        {
          Icon(
            painterResource(AgentMarks.resource(kind) ?: R.drawable.ic_chat),
            contentDescription = null,
            modifier = Modifier.size(20.dp),
          )
        }
      },
    trailingContent = {
      if (choice.chosen)
        Icon(
          Icons.Filled.Check,
          contentDescription = null,
          tint = MaterialTheme.colorScheme.primary,
        )
    },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier =
      Modifier.selectable(selected = choice.chosen, role = Role.RadioButton, onClick = pick)
        .padding(horizontal = 8.dp),
  )
}

@Composable
private fun SheetRow(label: String, value: String, open: () -> Unit) {
  ListItem(
    headlineContent = { Text(label) },
    trailingContent = {
      Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
          value,
          style = MaterialTheme.typography.bodyLarge,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
          modifier = Modifier.widthIn(max = 220.dp),
        )
        Icon(
          Icons.AutoMirrored.Filled.KeyboardArrowRight,
          contentDescription = null,
          modifier = Modifier.size(20.dp),
        )
      }
    },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier = Modifier.clickable(onClick = open).padding(horizontal = 8.dp),
  )
}

/** How much of a context is used, in percent. */
fun percentUsed(context: ChatContext): Int =
  if (context.total == 0uL) 0 else (context.used * 100u / context.total).toInt().coerceAtMost(100)

@Composable
private fun ContextRow(context: ChatContext, compacts: Boolean, compact: () -> Unit) {
  val percent = percentUsed(context)
  val used = tokensText(context.used)
  val total = tokensText(context.total)
  val said = stringResource(R.string.context_used, used, total, percent)
  ListItem(
    headlineContent = { Text(stringResource(R.string.context)) },
    supportingContent = {
      Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.semantics(mergeDescendants = true) { contentDescription = said },
      ) {
        CircularProgressIndicator(
          progress = { percent / 100f },
          strokeWidth = 2.5.dp,
          color =
            when {
              percent >= 90 -> MaterialTheme.colorScheme.error
              percent >= 70 -> AgentStatus.WORKING.tint
              else -> MaterialTheme.colorScheme.onSurfaceVariant
            },
          modifier = Modifier.padding(end = 8.dp).size(16.dp),
        )
        Text("$used / $total")
      }
    },
    trailingContent = {
      if (compacts) TextButton(onClick = compact) { Text(stringResource(R.string.compact)) }
    },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier = Modifier.padding(horizontal = 8.dp),
  )
}
