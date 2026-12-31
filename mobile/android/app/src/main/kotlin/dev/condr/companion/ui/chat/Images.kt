package dev.condr.companion.ui.chat

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import dev.condr.companion.R
import dev.condr.companion.model.OpenChat
import dev.condr.companion.model.Viewing
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.MobileException

// The images of the conversation, small in their rows and large over the page (ADR 0115).

/** As many stand beside one another as the narrowest phone has room for. */
private const val MOST = 3
private val HEIGHT = 80.dp
private val SHAPE = RoundedCornerShape(14.dp)

/** How far a double tap brings an image near, and fingers do at most. */
private const val NEAR = 3f
private const val NEAREST = 8f

/** What a message or a row of steps shows: one line of it, or all once that is asked for. */
@Composable
fun ImageStrip(
  images: List<ChatImage>,
  chat: OpenChat,
  modifier: Modifier = Modifier,
  widest: Dp = 105.dp,
  atEnd: Boolean = false,
  hold: (() -> Unit)? = null,
) {
  if (images.isEmpty()) return
  var all by rememberSaveable { mutableStateOf(false) }
  val shown = if (all) images.size else minOf(images.size, MOST)
  val tiles = if (all && images.size > MOST) shown + 1 else shown
  Column(
    modifier,
    verticalArrangement = Arrangement.spacedBy(6.dp),
    horizontalAlignment = if (atEnd) Alignment.End else Alignment.Start,
  ) {
    for (line in (0 until tiles).chunked(MOST)) {
      Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for (index in line) {
          if (index == shown) {
            Less { all = false }
            continue
          }
          val more = if (index == shown - 1) images.size - shown else 0
          Picture(images[index], chat, HEIGHT, widest, more, hold) {
            if (more > 0) all = true else chat.viewing = Viewing(images, index)
          }
        }
      }
    }
  }
}

@Composable
private fun Less(tap: () -> Unit) {
  Box(
    Modifier.size(48.dp, HEIGHT)
      .clip(SHAPE)
      .background(MaterialTheme.colorScheme.surfaceContainerHigh)
      .clickable(role = Role.Button, onClick = tap),
    contentAlignment = Alignment.Center,
  ) {
    Icon(
      Icons.Filled.KeyboardArrowUp,
      contentDescription = stringResource(R.string.images_less),
      tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
  }
}

/** An image of the Device's as [decode] makes it, asked for again once the phone caught up. */
@Composable
private fun fetched(
  image: ChatImage,
  chat: OpenChat,
  known: ImageBitmap?,
  decode: suspend (ByteArray) -> ImageBitmap?,
): State<Result<ImageBitmap>?> =
  produceState(known?.let { Result.success(it) }, image.id, chat.catchUps) {
    if (value?.isSuccess == true) return@produceState
    value =
      try {
        decode(chat.image(image.id))?.let { Result.success(it) }
          ?: Result.failure(MobileException.Invalid(image.name ?: image.mime))
      } catch (failure: MobileException) {
        Result.failure(failure)
      }
  }

/**
 * One of them, fetched as it comes into view, its place kept while it does: as wide as its shape
 * asks for, up to [widest]. With [more] it says how many are not shown.
 */
@Composable
fun Picture(
  image: ChatImage,
  chat: OpenChat,
  height: Dp,
  widest: Dp = height,
  more: Int = 0,
  hold: (() -> Unit)? = null,
  tap: (() -> Unit)? = null,
) {
  val shown by fetched(image, chat, Pictures.known(image.id)) { Pictures.decoded(image.id, it) }
  val picture = shown?.getOrNull()
  val failed = shown?.isFailure == true
  val width =
    if (picture == null) minOf(height, widest)
    else (height * picture.width.toFloat() / picture.height.toFloat()).coerceIn(44.dp, widest)
  val name =
    if (more > 0) stringResource(R.string.and_more, more)
    else image.name ?: stringResource(R.string.image)
  val opens = tap != null && (more > 0 || !failed)
  Box(
    Modifier.size(width, height)
      .clip(SHAPE)
      .background(MaterialTheme.colorScheme.surfaceContainerHigh)
      .then(
        if (opens) Modifier.combinedClickable(role = Role.Button, onLongClick = hold, onClick = tap)
        else Modifier,
      )
      .semantics { contentDescription = name },
    contentAlignment = Alignment.Center,
  ) {
    when {
      picture != null ->
        Image(
          picture,
          contentDescription = null,
          contentScale = ContentScale.Crop,
          modifier = Modifier.fillMaxSize(),
        )
      failed && more == 0 ->
        Icon(
          painterResource(R.drawable.ic_image_off),
          contentDescription = null,
          tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
      !failed -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
    }
    if (more > 0)
      Box(
        Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)),
        contentAlignment = Alignment.Center,
      ) {
        Text(
          "+$more",
          style = MaterialTheme.typography.titleMedium,
          color = Color.White,
          modifier = Modifier.clearAndSetSemantics {},
        )
      }
  }
}

/** Images over the whole screen, one at a time: a swipe leads to those beside it. */
@Composable
fun ImageViewer(viewing: Viewing, chat: OpenChat, close: () -> Unit) {
  Dialog(
    onDismissRequest = close,
    DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
  ) {
    val view = LocalView.current
    SideEffect {
      val window = (view.parent as? DialogWindowProvider)?.window ?: return@SideEffect
      // It is black in the light theme too.
      WindowCompat.getInsetsController(window, view).apply {
        isAppearanceLightStatusBars = false
        isAppearanceLightNavigationBars = false
      }
    }
    val pages = rememberPagerState(viewing.at) { viewing.images.size }
    var near by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize().background(Color.Black).testTag("images")) {
      HorizontalPager(pages, Modifier.fillMaxSize(), userScrollEnabled = !near) { page ->
        Large(viewing.images[page], chat, page == pages.settledPage) { near = it }
      }
      Row(
        Modifier.fillMaxWidth()
          .background(Color.Black.copy(alpha = 0.55f))
          .statusBarsPadding()
          .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
      ) {
        IconButton(onClick = close) {
          Icon(
            Icons.AutoMirrored.Filled.ArrowBack,
            contentDescription = stringResource(R.string.back),
            tint = Color.White,
          )
        }
        Text(
          viewing.images[pages.currentPage].name ?: stringResource(R.string.image),
          style = MaterialTheme.typography.titleMedium,
          color = Color.White,
          maxLines = 1,
          overflow = TextOverflow.MiddleEllipsis,
          modifier = Modifier.weight(1f),
        )
        if (viewing.images.size > 1)
          Text(
            "${pages.currentPage + 1} / ${viewing.images.size}",
            style = MaterialTheme.typography.labelLarge,
            color = Color.White,
            modifier = Modifier.padding(end = 12.dp),
          )
      }
    }
  }
}

/** One of them, which two fingers or a double tap bring near; `near` hears of it. */
@Composable
private fun Large(image: ChatImage, chat: OpenChat, onShow: Boolean, near: (Boolean) -> Unit) {
  val shown by fetched(image, chat, null) { Pictures.large(it) }
  var scale by remember { mutableFloatStateOf(1f) }
  var offset by remember { mutableStateOf(Offset.Zero) }
  var size by remember { mutableStateOf(IntSize.Zero) }
  fun show(next: Float, at: Offset) {
    scale = next.coerceIn(1f, NEAREST)
    val room = Offset(size.width * (scale - 1) / 2, size.height * (scale - 1) / 2)
    offset = Offset(at.x.coerceIn(-room.x, room.x), at.y.coerceIn(-room.y, room.y))
    near(scale > 1f)
  }
  val fingers = rememberTransformableState { between, zoom, pan, _ ->
    val middle = Offset(size.width / 2f, size.height / 2f)
    val held = if (between.isSpecified) between - middle else Offset.Zero
    val to = (scale * zoom).coerceIn(1f, NEAREST)
    show(to, held - (held - offset) * (to / scale) + pan)
  }
  // One that was left is whole again when it comes back.
  LaunchedEffect(onShow) { if (!onShow && scale > 1f) show(1f, Offset.Zero) }
  Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
    val picture = shown?.getOrNull()
    val failure = shown?.exceptionOrNull()
    val name = image.name ?: stringResource(R.string.image)
    when {
      picture != null ->
        Image(
          picture,
          contentDescription = name,
          contentScale = ContentScale.Fit,
          modifier =
            Modifier.fillMaxSize()
              .onSizeChanged { size = it }
              .pointerInput(Unit) {
                detectTapGestures(
                  onDoubleTap = { tap ->
                    val middle = Offset(size.width / 2f, size.height / 2f)
                    if (scale > 1f) show(1f, Offset.Zero)
                    else show(NEAR, (middle - tap) * (NEAR - 1))
                  },
                )
              }
              .transformable(fingers, canPan = { scale > 1f })
              .graphicsLayer {
                scaleX = scale
                scaleY = scale
                translationX = offset.x
                translationY = offset.y
              },
        )
      failure != null ->
        Text(
          stringResource(R.string.image_not_shown, failure.message ?: name),
          style = MaterialTheme.typography.bodyMedium,
          color = Color.White,
          textAlign = TextAlign.Center,
          modifier = Modifier.padding(32.dp),
        )
      else -> CircularProgressIndicator(Modifier.size(32.dp), color = Color.White)
    }
  }
}
