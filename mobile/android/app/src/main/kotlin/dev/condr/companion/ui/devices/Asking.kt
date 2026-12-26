package dev.condr.companion.ui.devices

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.ui.LocalStores
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.condr_mobile.AgentChoice
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.WorkspaceView

/**
 * What a form asks of the computer. The form stays, with what was entered, until that worked, and
 * shows why it did not (ADR 0112). Leaving the form drops the answer, not the request.
 */
class Asking(private val scope: CoroutineScope) {
  var error: String? by mutableStateOf(null)
    private set

  var working by mutableStateOf(false)
    private set

  fun run(action: suspend () -> Unit) {
    if (working) return
    error = null
    working = true
    scope.launch {
      try {
        action()
      } catch (failure: MobileException) {
        error = failure.message
      } finally {
        working = false
      }
    }
  }
}

@Composable
fun rememberAsking(): Asking {
  val scope = rememberCoroutineScope()
  return remember { Asking(scope) }
}

/** A name or path goes as it is typed. */
val VERBATIM =
  KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)

/** A form over the whole screen: close, its one action, and the reason the last try failed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AskingPage(
  title: String,
  subtitle: String?,
  confirm: String,
  ready: Boolean,
  asking: Asking,
  close: () -> Unit,
  action: suspend () -> Unit,
  destructive: Boolean = false,
  content: @Composable ColumnScope.() -> Unit,
) {
  Scaffold(
    modifier = Modifier.imePadding(),
    topBar = {
      TopAppBar(
        navigationIcon = {
          IconButton(onClick = close) {
            Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.cancel))
          }
        },
        title = {
          Column {
            Text(title, style = MaterialTheme.typography.titleLarge)
            if (subtitle != null) {
              Text(
                subtitle,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
              )
            }
          }
        },
        actions = { ConfirmButton(confirm, ready, asking, destructive, action) },
      )
    },
    bottomBar = {
      asking.error?.let { Problem(it, Modifier.navigationBarsPadding().padding(bottom = 8.dp)) }
    },
  ) { insets ->
    Column(
      Modifier.fillMaxSize().padding(insets).verticalScroll(rememberScrollState()),
      content = content,
    )
  }
}

@Composable
private fun ConfirmButton(
  label: String,
  ready: Boolean,
  asking: Asking,
  destructive: Boolean,
  action: suspend () -> Unit,
) {
  if (asking.working) {
    CircularProgressIndicator(Modifier.padding(12.dp).size(24.dp), strokeWidth = 2.dp)
  } else {
    TextButton(
      enabled = ready,
      onClick = { asking.run(action) },
      modifier = Modifier.testTag("confirm"),
    ) {
      Text(
        label,
        color =
          if (destructive && ready) MaterialTheme.colorScheme.error else LocalContentColor.current,
      )
    }
  }
}

@Composable
fun Problem(message: String, modifier: Modifier = Modifier) {
  Text(
    message,
    style = MaterialTheme.typography.bodyMedium,
    color = MaterialTheme.colorScheme.error,
    modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
  )
}

/** One line of a form: what it sets and what it is set to; none while that loads. */
@Composable
fun FormRow(label: String, value: String?, open: () -> Unit) {
  ListItem(
    headlineContent = { Text(label) },
    trailingContent = {
      if (value == null) {
        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
      } else {
        Text(
          value,
          style = MaterialTheme.typography.bodyLarge,
          maxLines = 1,
          // A path is told apart by its end.
          overflow = TextOverflow.StartEllipsis,
          modifier = Modifier.widthIn(max = 240.dp),
        )
      }
    },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    modifier = Modifier.clickable(enabled = value != null, onClick = open),
  )
}

/** A [FormRow] that opens its choices as a menu. */
@Composable
fun <T> ChoiceRow(
  label: String,
  value: String?,
  choices: List<Pair<T, String>>,
  pick: (T) -> Unit,
) {
  var open by remember { mutableStateOf(false) }
  Box {
    FormRow(label, value) { open = true }
    DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
      for ((choice, name) in choices) {
        DropdownMenuItem(
          text = { Text(name) },
          onClick = {
            open = false
            pick(choice)
          },
        )
      }
    }
  }
}

/**
 * Which Agent a new Pane starts: the last one picked, else the computer's first, or none. `agent`
 * is its kind id, empty for none, and null until the computer said what it has. Picking also tells
 * whether that Agent can open as a Chat.
 */
@Composable
fun AgentPicker(address: String, agent: String?, pick: (String, chat: Boolean) -> Unit) {
  val stores = LocalStores.current
  var choices by remember { mutableStateOf<List<AgentChoice>?>(null) }
  var problem by remember { mutableStateOf<String?>(null) }
  LaunchedEffect(address) {
    val offered =
      try {
        stores.session.agentsToStart(address)
      } catch (failure: MobileException) {
        problem = failure.message
        emptyList()
      }
    choices = offered
    if (agent == null) {
      val last = stores.preferences.lastAgent
      val first = offered.firstOrNull { it.kind == last } ?: offered.firstOrNull()
      if (first == null || last?.isEmpty() == true) pick("", false)
      else pick(first.kind, first.chat)
    }
  }
  val offered = choices
  val none = stringResource(R.string.no_agent)
  ChoiceRow(
    stringResource(R.string.agent),
    if (offered == null || agent == null) null
    else offered.firstOrNull { it.kind == agent }?.label ?: none,
    listOf("" to none) + offered.orEmpty().map { it.kind to it.label },
  ) { kind ->
    pick(kind, offered.orEmpty().any { it.kind == kind && it.chat })
  }
  problem?.let { Problem(it) }
}

/** A terminal in a Workspace that is there already. */
@Composable
fun NewTerminalDialog(address: String, workspace: WorkspaceView, dismiss: () -> Unit) {
  val stores = LocalStores.current
  val asking = rememberAsking()
  var agent by remember { mutableStateOf<String?>(null) }
  AlertDialog(
    onDismissRequest = dismiss,
    title = { Text(stringResource(R.string.new_terminal)) },
    text = {
      Column {
        AgentPicker(address, agent) { kind, _ -> agent = kind }
        asking.error?.let { Problem(it) }
      }
    },
    confirmButton = {
      ConfirmButton(stringResource(R.string.create), agent != null, asking, destructive = false) {
        val ref = stores.session.createTerminal(address, workspace.id, agent?.ifEmpty { null })
        stores.preferences.lastAgent = agent
        dismiss()
        stores.router.path.add(DeviceRoute.Pane(ref))
      }
    },
    dismissButton = { TextButton(onClick = dismiss) { Text(stringResource(R.string.cancel)) } },
  )
}
