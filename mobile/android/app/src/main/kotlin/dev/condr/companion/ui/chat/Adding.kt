package dev.condr.companion.ui.chat

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.DrawableRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import dev.condr.companion.R
import dev.condr.companion.model.Attachment
import dev.condr.companion.model.OpenRoom
import dev.condr.companion.model.fileName
import dev.condr.companion.ui.LocalStores
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What this phone can put into a message (ADR 0115). */
class Adding(
  val camera: () -> Unit,
  val photos: () -> Unit,
  val files: () -> Unit,
  val text: (String) -> Unit,
)

/** Belongs to the page and not to the composer, which a Request may replace meanwhile. */
@Composable
fun rememberAdding(room: OpenRoom): Adding {
  val alerts = LocalStores.current.alerts
  val context = LocalContext.current.applicationContext
  val resources = LocalResources.current
  // Decoding and copying go on without the page.
  val scope = room.writing.scope
  /** Where the camera puts its photo; the system may end the app while it is open. */
  var taken by rememberSaveable { mutableStateOf<String?>(null) }

  suspend fun attachPhoto(uri: Uri, name: String?) {
    val jpeg = context.contentResolver.photo(uri)
    if (jpeg == null)
      alerts.report(
        resources.getString(R.string.image_unreadable, name ?: resources.getString(R.string.image)),
      )
    else room.attach(Attachment(name, Attachment.Source.Picture(jpeg)))
  }

  val camera =
    rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { done ->
      val file = taken?.let { File(photoDirectory(context), it) }
      taken = null
      scope.launch {
        if (done && file != null) attachPhoto(Uri.fromFile(file), null)
        file?.delete()
      }
    }
  val photos =
    rememberLauncherForActivityResult(
      ActivityResultContracts.PickMultipleVisualMedia(),
    ) { chosen ->
      scope.launch {
        for (uri in chosen) {
          attachPhoto(uri, withContext(Dispatchers.IO) { context.contentResolver.nameOf(uri) })
        }
      }
    }
  val files =
    rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { chosen ->
      scope.attachFiles(chosen, context, room, alerts::report)
    }
  return remember(room) {
    Adding(
      camera = {
        val file = File(photoDirectory(context), "${UUID.randomUUID()}.jpg")
        taken = file.name
        try {
          camera.launch(photoUri(context, file))
        } catch (failure: android.content.ActivityNotFoundException) {
          alerts.report(failure.message.orEmpty())
        }
      },
      photos = {
        photos.launch(
          PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
        )
      },
      files = { files.launch(arrayOf("*/*")) },
      text = { text ->
        scope.launch {
          val file =
            withContext(Dispatchers.IO) {
              newFile(context, "pasted-text.txt").apply { writeText(text) }
            }
          room.attach(file(file))
        }
      },
    )
  }
}

private fun CoroutineScope.attachFiles(
  chosen: List<Uri>,
  context: Context,
  room: OpenRoom,
  report: (String) -> Unit,
) = launch {
  for (uri in chosen) {
    try {
      room.attach(
        withContext(Dispatchers.IO) { image(context, uri) ?: file(copied(context, uri)) },
      )
    } catch (failure: IOException) {
      report(failure.message.orEmpty())
    } catch (failure: SecurityException) {
      report(failure.message.orEmpty())
    }
  }
}

private fun file(copy: File) = Attachment(copy.name, Attachment.Source.Copy(copy))

/** One chosen as a file is shown to the Agent all the same; none for what is no image. */
private suspend fun image(context: Context, uri: Uri): Attachment? {
  val resolver = context.contentResolver
  if (resolver.getType(uri)?.startsWith("image/") != true) return null
  val jpeg = resolver.photo(uri) ?: return null
  return Attachment(resolver.nameOf(uri), Attachment.Source.Picture(jpeg))
}

private fun photoDirectory(context: Context) = File(context.cacheDir, "photos").apply { mkdirs() }

private fun photoUri(context: Context, file: File): Uri =
  FileProvider.getUriForFile(context, "${context.packageName}.files", file)

/** A copy under the name it had, which is the name it gets on the Device. */
private fun copied(context: Context, uri: Uri): File {
  val file = newFile(context, context.contentResolver.nameOf(uri) ?: "file")
  val input = context.contentResolver.openInputStream(uri) ?: throw IOException(uri.lastPathSegment)
  input.use { from -> file.outputStream().use { from.copyTo(it) } }
  return file
}

private fun newFile(context: Context, name: String): File =
  File(File(copiesDirectory(context), "${UUID.randomUUID()}").apply { mkdirs() }, name)

/** The copies left by an app that ended, which no draft names. */
fun leftCopies(context: Context): List<File> =
  copiesDirectory(context).listFiles().orEmpty().toList()

private fun copiesDirectory(context: Context) = File(context.cacheDir, "chat")

/** The name the app that has it gives, which may be anything, as a plain file name. */
private fun ContentResolver.nameOf(uri: Uri): String? =
  try {
      query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
      }
    } catch (_: RuntimeException) {
      // Another app answers here, in its own way.
      null
    }
    ?.let(::plainName)

/** `name` as one name in a directory; none where nothing of it is left. */
fun plainName(name: String): String? =
  fileName(name).filterNot { it.isISOControl() }.takeIf { it.isNotBlank() && it.trim('.') != "" }

/** Camera, photos, files, and the commands where there are any. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSheet(adding: Adding, commands: (() -> Unit)?, dismiss: () -> Unit) {
  fun then(action: () -> Unit) = {
    dismiss()
    action()
  }
  ModalBottomSheet(onDismissRequest = dismiss) {
    SheetTitle(stringResource(R.string.add))
    Row(
      horizontalArrangement = Arrangement.spacedBy(10.dp),
      modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
      Tile(R.drawable.ic_camera, stringResource(R.string.camera), then(adding.camera))
      Tile(R.drawable.ic_image, stringResource(R.string.photos), then(adding.photos))
      Tile(R.drawable.ic_folder, stringResource(R.string.files), then(adding.files))
    }
    if (commands != null)
      ListItem(
        headlineContent = { Text(stringResource(R.string.commands_and_skills)) },
        leadingContent = { Text("/", style = MaterialTheme.typography.titleLarge) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier =
          Modifier.clickable(onClick = then(commands))
            .padding(horizontal = 8.dp)
            .testTag("commands"),
      )
    Spacer(Modifier.height(24.dp))
  }
}

@Composable
private fun RowScope.Tile(@DrawableRes icon: Int, label: String, act: () -> Unit) {
  Surface(
    onClick = act,
    shape = RoundedCornerShape(20.dp),
    color = MaterialTheme.colorScheme.surfaceContainerHighest,
    modifier = Modifier.weight(1f),
  ) {
    Column(
      horizontalAlignment = Alignment.CenterHorizontally,
      verticalArrangement = Arrangement.spacedBy(8.dp),
      modifier = Modifier.padding(vertical = 16.dp),
    ) {
      Icon(painterResource(icon), contentDescription = null, modifier = Modifier.size(24.dp))
      Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1)
    }
  }
}
