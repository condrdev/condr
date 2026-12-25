package dev.condr.companion.ui.devices

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.AssistChip
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.ui.LocalStores
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import uniffi.condr_mobile.FolderListing
import uniffi.condr_mobile.MobileException

/**
 * The computer's folders, one level at a time (ADR 0002). The path can be typed too: a Windows
 * drive has no folder above it to reach another from.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderBrowser(address: String, start: String, back: () -> Unit, choose: (String) -> Unit) {
  val session = LocalStores.current.session
  val scope = rememberCoroutineScope()
  var path by rememberSaveable { mutableStateOf(start) }
  var listing by remember { mutableStateOf<FolderListing?>(null) }
  var problem by remember { mutableStateOf<String?>(null) }
  var opening by remember { mutableStateOf<Job?>(null) }

  fun open(asked: String, then: (String) -> Unit = {}) {
    opening?.cancel()
    opening = scope.launch {
      try {
        val opened = session.browse(address, asked)
        problem = null
        listing = opened
        path = opened.path
        then(opened.path)
      } catch (failure: MobileException) {
        problem = failure.message
      }
    }
  }

  LaunchedEffect(address) { open(path) }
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
        title = { Text(stringResource(R.string.choose_folder)) },
        actions = {
          // A typed path is looked at first, so what is chosen is a folder that is there.
          TextButton(
            enabled = path.isNotBlank(),
            onClick = { if (path == listing?.path) choose(path) else open(path, choose) },
          ) {
            Text(stringResource(R.string.choose))
          }
        },
      )
    },
  ) { insets ->
    LazyColumn(Modifier.padding(insets).imePadding()) {
      item {
        OutlinedTextField(
          value = path,
          onValueChange = { path = it },
          singleLine = true,
          label = { Text(stringResource(R.string.path)) },
          isError = problem != null,
          supportingText = problem?.let { { Text(it) } },
          textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
          keyboardOptions = VERBATIM.copy(imeAction = ImeAction.Go),
          keyboardActions = KeyboardActions(onGo = { open(path) }),
          modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("path"),
        )
      }
      item {
        LazyRow(
          horizontalArrangement = Arrangement.spacedBy(8.dp),
          contentPadding =
            androidx.compose.foundation.layout.PaddingValues(horizontal = 16.dp, vertical = 8.dp),
        ) {
          items(session.places(address)) { place ->
            AssistChip(
              onClick = { open(place.path) },
              label = { Text(place.name) },
              leadingIcon = { Icon(painterResource(R.drawable.ic_folder), null) },
            )
          }
        }
      }
      val shown = listing ?: return@LazyColumn
      shown.parent?.let { parent ->
        item {
          ListItem(
            headlineContent = { Text(stringResource(R.string.parent_folder)) },
            leadingContent = { Icon(Icons.Filled.KeyboardArrowUp, null) },
            modifier = Modifier.clickable { open(parent) },
          )
        }
      }
      items(shown.folders, key = { it.path }) { folder ->
        ListItem(
          headlineContent = {
            Text(folder.name, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
          },
          leadingContent = { Icon(painterResource(R.drawable.ic_folder), null) },
          modifier = Modifier.clickable { open(folder.path) },
        )
      }
      if (shown.truncated) {
        item {
          Text(
            stringResource(R.string.folders_truncated, shown.folders.size),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(16.dp),
          )
        }
      }
    }
  }
}
