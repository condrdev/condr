package dev.condr.companion.ui.devices

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.model.DeviceRoute
import dev.condr.companion.ui.LocalStores
import uniffi.condr_mobile.MobileException
import uniffi.condr_mobile.NewWorkspace
import uniffi.condr_mobile.WorktreeOptions
import uniffi.condr_mobile.cleanBranchName
import uniffi.condr_mobile.cloneDirectoryName

private enum class Way(@get:StringRes val label: Int, @get:StringRes val confirm: Int) {
  OPEN(R.string.open, R.string.open),
  CLONE(R.string.clone, R.string.clone),
  FOLDER(R.string.new_folder, R.string.create),
  WORKTREE(R.string.worktree, R.string.create),
}

/** What the page shows over its form while one of its rows is being chosen. */
private enum class Choosing {
  OPENED,
  PARENT,
  START,
}

/**
 * New Workspace, as on the desktop: a folder that is there, a clone, a new folder, or a worktree of
 * a repository that is open (ADR 0059, ADR 0112). Then its terminal opens, where the first message
 * is typed. For a worktree the Server's own rule picks the folder and copies the include files (ADR
 * 0083).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewWorkspacePage(route: DeviceRoute.NewWorkspace) {
  val stores = LocalStores.current
  val session = stores.session
  val address = route.address
  val asking = rememberAsking()
  val repositories =
    (session.workspaces[address] ?: emptyList()).filter {
      it.takesWorktrees && (route.repository == null || it.id == route.repository)
    }
  var way by rememberSaveable {
    mutableStateOf(if (route.repository == null) Way.OPEN else Way.WORKTREE)
  }
  var choosing by rememberSaveable { mutableStateOf<Choosing?>(null) }
  var opened by rememberSaveable { mutableStateOf("") }
  /** The folder that will hold a clone or a new one. */
  var parent by rememberSaveable {
    mutableStateOf(session.places(address).firstOrNull()?.path ?: "")
  }
  var url by rememberSaveable { mutableStateOf("") }
  var name by rememberSaveable { mutableStateOf("") }
  var repository by remember { mutableStateOf(repositories.firstOrNull()?.id) }
  var branch by rememberSaveable { mutableStateOf("") }
  /** The branch to start from; none is the one the repository is on. */
  var start by rememberSaveable { mutableStateOf<String?>(null) }
  var options by remember { mutableStateOf<WorktreeOptions?>(null) }
  var optionsProblem by remember { mutableStateOf<String?>(null) }
  var runsSetup by rememberSaveable { mutableStateOf(false) }
  var agent by rememberSaveable { mutableStateOf<String?>(null) }
  var hasChat by rememberSaveable { mutableStateOf(false) }
  var opensChat by rememberSaveable { mutableStateOf(stores.preferences.opensChat) }

  LaunchedEffect(way, repository) {
    val asked = repository
    if (way != Way.WORKTREE || asked == null || options != null) return@LaunchedEffect
    optionsProblem = null
    try {
      val loaded = session.worktreeOptions(address, asked)
      options = loaded
      runsSetup = loaded.setup != null && loaded.setupApproved
    } catch (failure: MobileException) {
      optionsProblem = failure.message
    }
  }

  when (choosing) {
    Choosing.OPENED ->
      return FolderBrowser(address, opened, back = { choosing = null }) {
        opened = it
        choosing = null
      }
    Choosing.PARENT ->
      return FolderBrowser(address, parent, back = { choosing = null }) {
        parent = it
        choosing = null
      }
    Choosing.START ->
      return BranchList(options?.branches ?: emptyList(), start, back = { choosing = null }) {
        start = it
        choosing = null
      }
    null -> {}
  }

  val cloneName = cloneDirectoryName(url)
  val typed = name.trim().ifEmpty { null }
  /** What the fields ask for, once they are enough to ask. */
  val place: NewWorkspace? =
    when (way) {
      Way.OPEN -> if (opened.isEmpty()) null else NewWorkspace.Open(opened)
      Way.CLONE ->
        (typed ?: cloneName)
          ?.takeIf { parent.isNotEmpty() && url.isNotBlank() }
          ?.let { NewWorkspace.Clone(url, parent, it) }
      Way.FOLDER ->
        typed?.takeIf { parent.isNotEmpty() }?.let { NewWorkspace.Directory(parent, it) }
      Way.WORKTREE -> {
        val of = repository
        val shown = options
        if (of == null || shown == null || branch.isEmpty()) null
        else
          NewWorkspace.Worktree(
            of,
            branch,
            start ?: shown.current,
            if (runsSetup) shown.setup else null,
          )
      }
    }
  // A clone runs in the Workspace's first terminal, so no Agent can.
  val startsAgent = way != Way.CLONE
  val choosesChat = startsAgent && hasChat && session.device(address)?.chats == true
  AskingPage(
    title =
      stringResource(
        if (route.repository == null) R.string.new_workspace else R.string.new_worktree,
      ),
    subtitle =
      if (route.repository == null) session.device(address)?.label
      else repositories.firstOrNull()?.name,
    confirm = stringResource(way.confirm),
    ready = place != null && (!startsAgent || agent != null),
    asking = asking,
    close = { stores.router.path.remove(route) },
    action = {
      if (place != null) {
        val ref =
          session.createWorkspace(
            address,
            place,
            agent?.takeIf { startsAgent && it.isNotEmpty() },
            chat = choosesChat && opensChat,
          )
        if (startsAgent) stores.preferences.lastAgent = agent
        if (choosesChat) stores.preferences.opensChat = opensChat
        stores.router.path.remove(route)
        stores.router.path.add(DeviceRoute.Pane(ref))
      }
    },
  ) {
    if (route.repository == null) {
      val ways = Way.entries.filter { it != Way.WORKTREE || repositories.isNotEmpty() }
      SingleChoiceSegmentedButtonRow(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
      ) {
        ways.forEachIndexed { index, each ->
          SegmentedButton(
            selected = way == each,
            onClick = { way = each },
            shape = SegmentedButtonDefaults.itemShape(index, ways.size),
            icon = {},
            label = { Text(stringResource(each.label), maxLines = 1, softWrap = false) },
          )
        }
      }
    }
    when (way) {
      Way.OPEN ->
        FormRow(
          stringResource(R.string.folder),
          opened.ifEmpty { stringResource(R.string.choose) },
        ) {
          choosing = Choosing.OPENED
        }
      Way.CLONE -> {
        Field(stringResource(R.string.repository_url), url, keyboard = KeyboardType.Uri) {
          url = it
        }
        Field(stringResource(R.string.folder_name), name, placeholder = cloneName) { name = it }
        FormRow(
          stringResource(R.string.in_folder),
          parent.ifEmpty { stringResource(R.string.choose) },
        ) {
          choosing = Choosing.PARENT
        }
      }
      Way.FOLDER -> {
        Field(stringResource(R.string.folder_name), name) { name = it }
        FormRow(
          stringResource(R.string.in_folder),
          parent.ifEmpty { stringResource(R.string.choose) },
        ) {
          choosing = Choosing.PARENT
        }
      }
      Way.WORKTREE -> {
        if (repositories.size > 1) {
          ChoiceRow(
            stringResource(R.string.repository),
            repositories.firstOrNull { it.id == repository }?.name
              ?: stringResource(R.string.choose),
            repositories.map { it.id to it.name },
          ) {
            if (it != repository) {
              repository = it
              options = null
              start = null
            }
          }
        }
        Field(stringResource(R.string.new_branch), branch) { branch = cleanBranchName(it) }
        optionsProblem?.let { Problem(it) }
          ?: FormRow(
            stringResource(R.string.start_from),
            options?.let { start ?: it.current ?: stringResource(R.string.current_commit) },
          ) {
            choosing = Choosing.START
          }
        options?.setup?.let { setup ->
          ListItem(
            headlineContent = { Text(stringResource(R.string.run_setup)) },
            supportingContent = {
              Text(
                setup,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
              )
            },
            trailingContent = { Switch(checked = runsSetup, onCheckedChange = null) },
            modifier = Modifier.clickable { runsSetup = !runsSetup },
          )
          if (options?.setupApproved == false) {
            Text(
              stringResource(R.string.setup_unapproved),
              style = MaterialTheme.typography.bodySmall,
              color = MaterialTheme.colorScheme.onSurfaceVariant,
              modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
            )
          }
        }
      }
    }
    if (startsAgent)
      AgentPicker(address, agent) { kind, chat ->
        agent = kind
        hasChat = chat
      }
    if (choosesChat)
      ListItem(
        headlineContent = { Text(stringResource(R.string.opens_as)) },
        trailingContent = {
          SingleChoiceSegmentedButtonRow {
            listOf(true to R.string.chat, false to R.string.terminal).forEachIndexed {
              index,
              (chat, label) ->
              SegmentedButton(
                selected = opensChat == chat,
                onClick = { opensChat = chat },
                shape = SegmentedButtonDefaults.itemShape(index, 2),
                icon = {},
                label = { Text(stringResource(label), maxLines = 1, softWrap = false) },
              )
            }
          }
        },
      )
  }
}

@Composable
private fun Field(
  label: String,
  value: String,
  placeholder: String? = null,
  keyboard: KeyboardType = KeyboardType.Unspecified,
  change: (String) -> Unit,
) {
  OutlinedTextField(
    value = value,
    onValueChange = change,
    singleLine = true,
    label = { Text(label) },
    placeholder = placeholder?.let { { Text(it) } },
    keyboardOptions = VERBATIM.copy(keyboardType = keyboard),
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
  )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BranchList(
  branches: List<String>,
  chosen: String?,
  back: () -> Unit,
  choose: (String) -> Unit,
) {
  var search by rememberSaveable { mutableStateOf("") }
  BackHandler(onBack = back)
  Scaffold(
    topBar = {
      TopAppBar(
        navigationIcon = {
          IconButton(onClick = back) {
            Icon(
              Icons.AutoMirrored.Filled.ArrowBack,
              contentDescription = stringResource(R.string.back),
            )
          }
        },
        title = { Text(stringResource(R.string.start_from)) },
      )
    },
  ) { insets ->
    LazyColumn(Modifier.padding(insets).imePadding()) {
      item { Field(stringResource(R.string.search), search) { search = it } }
      items(branches.filter { it.contains(search, ignoreCase = true) }, key = { it }) { branch ->
        ListItem(
          headlineContent = { Text(branch, maxLines = 1, overflow = TextOverflow.MiddleEllipsis) },
          trailingContent = {
            if (branch == chosen)
              Icon(Icons.Filled.Check, contentDescription = stringResource(R.string.chosen))
          },
          modifier = Modifier.clickable { choose(branch) },
        )
      }
    }
  }
}
