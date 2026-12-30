package dev.condr.companion.ui.settings

import android.app.LocaleManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Build
import android.os.LocaleList
import androidx.annotation.RequiresApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MediumFlexibleTopAppBar
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.condr.companion.BuildConfig
import dev.condr.companion.R
import dev.condr.companion.model.Preferences
import dev.condr.companion.model.SettingsRoute
import dev.condr.companion.ui.LocalStores
import dev.condr.companion.ui.devices.ChoiceRow
import dev.condr.companion.ui.terminal.TerminalFont
import dev.condr.companion.ui.terminal.TerminalPalette
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen() {
  val stores = LocalStores.current
  val preferences = stores.preferences
  val router = stores.router
  val session = stores.session
  val lock = stores.lock
  val context = LocalContext.current
  val resources = LocalResources.current
  val scope = rememberCoroutineScope()
  val scroll = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
  Scaffold(
    modifier = Modifier.nestedScroll(scroll.nestedScrollConnection),
    topBar = {
      MediumFlexibleTopAppBar(
        title = { Text(stringResource(R.string.settings)) },
        scrollBehavior = scroll,
      )
    },
  ) { insets ->
    Column(
      Modifier.fillMaxSize()
        .padding(insets)
        .verticalScroll(rememberScrollState())
        .padding(horizontal = 16.dp, vertical = 8.dp),
      verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
      Group {
        Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(14.dp),
          modifier =
            Modifier.fillMaxWidth()
              .clickable { router.settingsPath.add(SettingsRoute.PhoneName) }
              .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
          Box(
            Modifier.size(52.dp)
              .background(
                MaterialTheme.colorScheme.surfaceContainerHighest,
                RoundedCornerShape(14.dp),
              ),
            contentAlignment = Alignment.Center,
          ) {
            Icon(
              painterResource(R.drawable.ic_phone),
              contentDescription = null,
              modifier = Modifier.size(28.dp),
            )
          }
          Column(Modifier.weight(1f)) {
            Text(
              preferences.phoneName.ifBlank { Preferences.systemDeviceName(context) },
              style = MaterialTheme.typography.titleMedium,
              fontWeight = FontWeight.SemiBold,
            )
            val count = session.devices.size
            Text(
              pluralStringResource(R.plurals.paired_computers, count, count),
              style = MaterialTheme.typography.bodyMedium,
              color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
          }
          Chevron()
        }
      }

      // Before Android 13 an app has no language of its own and follows the phone's.
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) Group { LanguageRow() }

      SectionHeader(stringResource(R.string.terminal))
      Group { TextSize(preferences) }

      SectionHeader(stringResource(R.string.chat))
      Group {
        val steer = stringResource(R.string.steer)
        val queue = stringResource(R.string.queue)
        ChoiceRow(
          stringResource(R.string.default_send),
          if (preferences.steers) steer else queue,
          listOf(true to steer, false to queue),
        ) {
          preferences.steers = it
        }
      }
      Footer(
        stringResource(if (preferences.steers) R.string.send_steers else R.string.send_queues),
      )

      SectionHeader(stringResource(R.string.security))
      Group {
        Row(
          verticalAlignment = Alignment.CenterVertically,
          modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp),
        ) {
          Text(
            stringResource(R.string.lock_with, stringResource(lock.method)),
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
          )
          Switch(
            checked = lock.enabled && lock.available,
            enabled = lock.available,
            onCheckedChange = { on -> scope.launch { lock.setEnabled(on) } },
          )
        }
        Separator()
        // The start of the key is enough to tell this phone's row apart under a computer's
        // Pair device page, and for `condr server revoke` there; a long press copies it whole.
        Row(
          verticalAlignment = Alignment.CenterVertically,
          modifier =
            Modifier.fillMaxWidth()
              .heightIn(min = 56.dp)
              .combinedClickable(
                onClick = {},
                onLongClick = {
                  context
                    .getSystemService(ClipboardManager::class.java)
                    .setPrimaryClip(ClipData.newPlainText("Condr key", session.fingerprint))
                  // From Android 13 on the system confirms a copy itself.
                  if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU)
                    stores.alerts.notify(resources.getString(R.string.copied))
                },
                onLongClickLabel = stringResource(R.string.copy_key),
              )
              .padding(horizontal = 16.dp),
        ) {
          Text(
            stringResource(R.string.key),
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
          )
          Text(
            session.fingerprint.take(8) + "…",
            style = MaterialTheme.typography.bodyLarge,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
          )
        }
        Separator()
        NavigationRow(stringResource(R.string.lost_phone)) {
          router.settingsPath.add(SettingsRoute.LostPhone)
        }
      }
      Footer(
        when {
          !lock.available -> stringResource(R.string.lock_unavailable)
          lock.enabled -> stringResource(R.string.lock_on, stringResource(lock.method))
          else -> stringResource(R.string.lock_off)
        },
      )

      Spacer(Modifier.height(8.dp))
      Group {
        Row(
          verticalAlignment = Alignment.CenterVertically,
          modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp),
        ) {
          Text(
            stringResource(R.string.version),
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
          )
          Text(
            BuildConfig.VERSION_NAME,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
          )
        }
        Separator()
        Row(
          verticalAlignment = Alignment.CenterVertically,
          modifier =
            Modifier.fillMaxWidth()
              .heightIn(min = 56.dp)
              .clickable {
                context.startActivity(
                  Intent(Intent.ACTION_VIEW, android.net.Uri.parse("https://condr.dev")),
                )
              }
              .padding(horizontal = 16.dp),
        ) {
          Text(
            "condr.dev",
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.weight(1f),
          )
          Icon(
            painterResource(R.drawable.ic_open_in_new),
            contentDescription = null,
            tint = MaterialTheme.colorScheme.outline,
            modifier = Modifier.size(18.dp),
          )
        }
      }
      Spacer(Modifier.height(24.dp))
    }
  }
}

/** The languages the app speaks, each by its own name, as `values-*` names them. */
private val languages =
  listOf("en" to "English", "zh-Hans" to "简体中文", "zh-Hant" to "繁體中文", "ja" to "日本語")

/**
 * The app's language, which the system keeps: the same choice as its page for Condr in the phone's
 * own settings (ADR 0066).
 */
@RequiresApi(Build.VERSION_CODES.TIRAMISU)
@Composable
private fun LanguageRow() {
  val locales = LocalContext.current.getSystemService(LocaleManager::class.java)
  val system = stringResource(R.string.language_system)
  // Choosing one recreates the Activity, so what is read here is never stale.
  val chosen = locales.applicationLocales.takeIf { !it.isEmpty }?.get(0)?.toLanguageTag()
  ChoiceRow(
    stringResource(R.string.language),
    languages.firstOrNull { (tag, _) -> chosen?.startsWith(tag) == true }?.second ?: system,
    listOf("" to system) + languages,
  ) {
    locales.applicationLocales = LocaleList.forLanguageTags(it)
  }
}

/** A section's rows on one rounded surface, as Android's own settings group them. */
@Composable
private fun Group(content: @Composable () -> Unit) {
  Surface(
    shape = RoundedCornerShape(24.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
    modifier = Modifier.fillMaxWidth(),
  ) {
    Column { content() }
  }
}

@Composable
private fun Separator() =
  HorizontalDivider(
    Modifier.padding(start = 16.dp),
    color = MaterialTheme.colorScheme.outlineVariant,
  )

@Composable
private fun Chevron() =
  Icon(
    Icons.AutoMirrored.Filled.KeyboardArrowRight,
    contentDescription = null,
    tint = MaterialTheme.colorScheme.outline,
  )

@Composable
private fun NavigationRow(title: String, open: () -> Unit) {
  Row(
    verticalAlignment = Alignment.CenterVertically,
    modifier =
      Modifier.fillMaxWidth()
        .heightIn(min = 56.dp)
        .clickable(onClick = open)
        .padding(horizontal = 16.dp),
  ) {
    Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
    Chevron()
  }
}

/** What a section's setting means, under it. */
@Composable
private fun Footer(text: String) {
  Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(horizontal = 16.dp),
  )
}

@Composable
private fun SectionHeader(title: String) {
  Text(
    title,
    style = MaterialTheme.typography.titleSmall,
    color = MaterialTheme.colorScheme.primary,
    modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp),
  )
}

/**
 * The terminal's text size, with two lines at the chosen size and about how many columns the phone
 * fits in portrait at it.
 */
@Composable
private fun TextSize(preferences: Preferences) {
  val measurer = rememberTextMeasurer()
  val density = LocalDensity.current
  Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
    Row(verticalAlignment = Alignment.CenterVertically) {
      Text(
        stringResource(R.string.text_size),
        style = MaterialTheme.typography.bodyLarge,
        modifier = Modifier.weight(1f),
      )
      Text(
        "%.1f sp".format(preferences.fontSize),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
      )
    }
    Row(
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Text("A", style = MaterialTheme.typography.labelSmall)
      // Continuous, kept to half points, as iOS's slider steps without drawing a tick per step.
      Slider(
        value = preferences.fontSize,
        onValueChange = { preferences.fontSize = (it * 2).roundToInt() / 2f },
        valueRange = Preferences.SMALLEST_FONT..Preferences.LARGEST_FONT,
        modifier = Modifier.weight(1f),
      )
      Text("A", style = MaterialTheme.typography.titleLarge)
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
      val style = TerminalFont.style(preferences.fontSize.sp)
      val cell = measurer.measure("0", style).size.width
      val columns = with(density) { ((maxWidth + 32.dp - 20.dp).toPx() / cell).toInt() }
      Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Column(
          Modifier.fillMaxWidth()
            .background(Color(TerminalPalette.BACKGROUND), RoundedCornerShape(12.dp))
            .padding(10.dp),
          verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
          val fg = Color(TerminalPalette.FOREGROUND)
          Text(
            buildAnnotatedString {
              withStyle(SpanStyle(color = Color(TerminalPalette.GREEN))) { append("● ") }
              withStyle(
                SpanStyle(
                  color = Color(TerminalPalette.BRIGHT_WHITE),
                  fontWeight = FontWeight.Bold,
                ),
              ) {
                append("Bash")
              }
              append("(cargo test)")
            },
            style = style,
            color = fg,
            maxLines = 1,
          )
          Text(
            buildAnnotatedString {
              withStyle(SpanStyle(color = Color(TerminalPalette.GRAY))) { append("  ⎿  ") }
              append("test result: ")
              withStyle(
                SpanStyle(color = Color(TerminalPalette.GREEN), fontWeight = FontWeight.Bold),
              ) {
                append("ok")
              }
              append(". 46 passed")
            },
            style = style,
            color = fg,
            maxLines = 1,
          )
        }
        Text(
          stringResource(R.string.columns, columns),
          style = MaterialTheme.typography.bodySmall,
          color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
      }
    }
  }
}

/** This phone's name, as each computer's Pair device page lists it (ADR 0040). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneNameScreen() {
  val stores = LocalStores.current
  val preferences = stores.preferences
  val session = stores.session
  val router = stores.router
  val context = LocalContext.current
  var draft by remember {
    mutableStateOf(preferences.phoneName.ifBlank { Preferences.systemDeviceName(context) })
  }
  val focus = remember { FocusRequester() }
  val scope = rememberCoroutineScope()
  LaunchedEffect(Unit) { focus.requestFocus() }
  // As the system's own name field does, leaving keeps what was typed.
  DisposableEffect(Unit) {
    onDispose {
      val name = draft.trim()
      if (name.isNotEmpty() && name != preferences.phoneName) {
        preferences.phoneName = name
        scope.launch { session.rename(name) }
      }
    }
  }
  Scaffold(
    topBar = {
      TopAppBar(
        title = { Text(stringResource(R.string.name)) },
        navigationIcon = {
          IconButton(onClick = { router.settingsPath.removeLastOrNull() }) {
            Icon(
              Icons.AutoMirrored.Filled.ArrowBack,
              contentDescription = stringResource(R.string.back),
            )
          }
        },
      )
    },
  ) { insets ->
    OutlinedTextField(
      value = draft,
      onValueChange = { draft = it },
      singleLine = true,
      label = { Text(stringResource(R.string.name)) },
      trailingIcon = {
        if (draft.isNotEmpty()) {
          IconButton(onClick = { draft = "" }) {
            Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.clear))
          }
        }
      },
      keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
      keyboardActions = KeyboardActions(onDone = { router.settingsPath.removeLastOrNull() }),
      modifier = Modifier.fillMaxWidth().padding(insets).padding(16.dp).focusRequester(focus),
    )
  }
}

/** What ADR 0040 asks the help to say: revocation is per computer. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LostPhoneScreen() {
  val router = LocalStores.current.router
  Scaffold(
    topBar = {
      TopAppBar(
        title = {},
        navigationIcon = {
          IconButton(onClick = { router.settingsPath.removeLastOrNull() }) {
            Icon(
              Icons.AutoMirrored.Filled.ArrowBack,
              contentDescription = stringResource(R.string.back),
            )
          }
        },
      )
    },
  ) { insets ->
    Column(
      Modifier.fillMaxSize().padding(insets).verticalScroll(rememberScrollState()).padding(24.dp),
      verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
      Icon(
        painterResource(R.drawable.ic_phone),
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(40.dp),
      )
      Text(
        stringResource(R.string.lost_phone),
        style = MaterialTheme.typography.headlineSmall,
        fontWeight = FontWeight.Bold,
      )
      Step(
        1,
        stringResource(R.string.lost_phone_revoke),
      )
      Step(2, stringResource(R.string.lost_phone_look))
      Step(3, stringResource(R.string.lost_phone_new))
    }
  }
}

@Composable
private fun Step(number: Int, text: String) {
  Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.Top) {
    Box(
      Modifier.size(24.dp)
        .background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape),
      contentAlignment = Alignment.Center,
    ) {
      Text("$number", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
    }
    Text(text, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
  }
}
