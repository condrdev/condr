package dev.condr.companion.ui.chat

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalLocaleList
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.condr.companion.R
import dev.condr.companion.ui.LocalStores
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatColumn

/** What a text `width` pixels wide is laid out for now. */
@Composable
fun rememberPaper(width: Int): Paper {
  val colors = MaterialTheme.colorScheme
  return Paper(
    width,
    LocalDensity.current,
    LocalLayoutDirection.current,
    LocalFontFamilyResolver.current,
    LocalLocaleList.current,
    text = colors.onSurface,
    muted = colors.onSurfaceVariant,
    link = colors.primary,
    behindCode = colors.surfaceContainerHighest,
  )
}

/** The rows of a text of its own, such as a plan; none until they are laid out. */
@Composable
fun rememberPieces(blocks: List<ChatBlock>, width: Int): List<Piece>? {
  val paper = rememberPaper(width)
  val latest by rememberUpdatedState(blocks)
  var pieces by remember { mutableStateOf<List<Piece>?>(null) }
  LaunchedEffect(paper) {
    // One text after the other: the layouts are not for two threads at once.
    val layouts = Layouts(paper)
    snapshotFlow { latest }
      .conflate()
      .collect { pieces = withContext(Dispatchers.Default) { layouts.pieces("", it) } }
  }
  return pieces
}

fun LazyListScope.pieces(pieces: List<Piece>, sideways: Sideways) {
  items(pieces, key = { it.key }) { PieceRow(it, sideways) }
}

/** How far each code block and table is scrolled sideways. */
class Sideways {
  private val blocks = HashMap<String, Across>()

  fun of(block: String): Across = blocks.getOrPut(block) { Across() }
}

/** Rows of a list that scroll sideways together, as far as the widest one seen. */
@Stable
class Across {
  var at by mutableFloatStateOf(0f)
    private set

  private var most = 0f
  private val scroll = ScrollableState { delta ->
    val before = at
    at = (at + delta).coerceIn(0f, most)
    at - before
  }

  /** A row has `hidden` pixels more than it shows. */
  fun reaches(hidden: Int) {
    if (hidden > most) most = hidden.toFloat()
  }

  /** For a row that draws itself moved by [at]. */
  fun Modifier.dragged(): Modifier =
    clipToBounds().scrollable(scroll, Orientation.Horizontal, reverseDirection = true)

  /** For a row as wide as its content. */
  fun Modifier.moved(): Modifier =
    dragged().layout { measurable, constraints ->
      val row = measurable.measure(constraints.copy(minWidth = 0, maxWidth = Constraints.Infinity))
      reaches(row.width - constraints.maxWidth)
      layout(constraints.maxWidth, row.height) { row.place(-at.roundToInt(), 0) }
    }
}

/**
 * Draws what [Layouts] laid out, and adds what a `Text` would have brought: links to tap and the
 * words TalkBack reads. `hold` is a long press.
 */
@Composable
fun PieceRow(piece: Piece, sideways: Sideways, hold: ((Offset) -> Unit)? = null) {
  val density = LocalDensity.current
  val quote = MaterialTheme.colorScheme.outlineVariant
  val bar = with(density) { 3.dp.toPx() }
  Box(
    Modifier.fillMaxWidth().height(with(density) { piece.height.toDp() }).drawBehind {
      for (left in piece.side.quotes) {
        drawRoundRect(
          quote,
          Offset(left.toFloat(), 0f),
          Size(bar, size.height),
          CornerRadius(bar / 2),
        )
      }
    },
  ) {
    when (piece) {
      is Piece.Text -> TextRow(piece, hold)
      is Piece.CodeHead -> CodeHead(piece)
      is Piece.Code -> CodeRow(piece, sideways, hold)
      is Piece.Table -> TableRow(piece, sideways, hold)
      is Piece.Rule ->
        HorizontalDivider(
          Modifier.align(Alignment.BottomCenter)
            .padding(start = with(density) { piece.side.text.toDp() }, end = MARGIN),
        )
    }
  }
}

@Composable
private fun TextRow(piece: Piece.Text, hold: ((Offset) -> Unit)?) {
  val density = LocalDensity.current
  val origin = Offset(piece.side.text.toFloat(), piece.above.toFloat())
  Canvas(
    Modifier.fillMaxSize()
      .held(piece, piece.said, hold, listOf(piece.laid)) { piece.laid.linkAt(it - origin) }
      .then(if (piece.heading) Modifier.semantics { heading() } else Modifier),
  ) {
    piece.marker?.let { drawText(it, topLeft = piece.markerAt(density)) }
    drawText(piece.laid, topLeft = origin)
  }
}

/** The link under `at`, which is in the text's own coordinates. */
private fun TextLayoutResult.linkAt(at: Offset): String? {
  if (at.y < 0 || at.y > size.height) return null
  val line = getLineForVerticalPosition(at.y)
  if (at.x < getLineLeft(line) || at.x > getLineRight(line)) return null
  val offset = getOffsetForPosition(at)
  return layoutInput.text.getStringAnnotations(LINK, offset, offset).firstOrNull()?.item
}

/** Opens a web or mail address; one no app takes does nothing. */
private fun openLink(context: Context, link: String) {
  if (!opens(link)) return
  try {
    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(link)))
  } catch (_: ActivityNotFoundException) {}
}

private val CORNER = 12.dp

@Composable
private fun Modifier.framed(piece: Piece, top: Dp = 0.dp, bottom: Dp = 0.dp): Modifier {
  val density = LocalDensity.current
  return with(density) {
      padding(
        start = piece.side.text.toDp(),
        end = MARGIN,
        top = piece.above.toDp(),
      )
    }
    .clip(RoundedCornerShape(top, top, bottom, bottom))
    .background(MaterialTheme.colorScheme.surfaceContainer)
}

@Composable
private fun CodeHead(piece: Piece.CodeHead) {
  val session = LocalStores.current.session
  Row(
    verticalAlignment = Alignment.CenterVertically,
    modifier = Modifier.fillMaxSize().framed(piece, top = CORNER).padding(start = INSIDE),
  ) {
    Text(
      piece.language,
      style = MaterialTheme.typography.labelMedium,
      color = MaterialTheme.colorScheme.onSurfaceVariant,
      maxLines = 1,
      modifier = Modifier.weight(1f),
    )
    IconButton(onClick = { session.copy(piece.code) }, Modifier.size(40.dp)) {
      Icon(
        painterResource(R.drawable.ic_copy),
        contentDescription = stringResource(R.string.copy),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.size(16.dp),
      )
    }
  }
}

@Composable
private fun CodeRow(piece: Piece.Code, sideways: Sideways, hold: ((Offset) -> Unit)?) {
  val inside = with(LocalDensity.current) { INSIDE.toPx() }
  val across = sideways.of(piece.block)
  Canvas(
    Modifier.fillMaxSize()
      .framed(piece, bottom = if (piece.last) CORNER else 0.dp)
      .across(across, piece.laid.size.width + 2 * inside)
      .held(piece, piece.text, hold),
  ) {
    drawText(piece.laid, topLeft = Offset(inside - across.at, 0f))
  }
}

@Composable
private fun TableRow(piece: Piece.Table, sideways: Sideways, hold: ((Offset) -> Unit)?) {
  val line = MaterialTheme.colorScheme.outlineVariant
  val density = LocalDensity.current
  val inside = with(density) { INSIDE.toPx() }
  val top = with(density) { CELL.toPx() }
  val across = sideways.of(piece.block)
  val wide = piece.columns.sum().toFloat()
  val place =
    with(density) {
      Modifier.padding(start = piece.side.text.toDp(), end = MARGIN, top = piece.above.toDp())
    }
  /** Where each cell's text stands in the row. */
  val origins =
    remember(piece, inside, top) {
      var x = 0f
      piece.laid.mapIndexed { column, cell ->
        val spare = piece.columns[column] - 2 * inside - cell.size.width
        val shift =
          when (piece.align.getOrNull(column)) {
            ChatColumn.TRAILING -> spare
            ChatColumn.CENTER -> spare / 2
            else -> 0f
          }
        Offset(x + inside + shift, top).also { x += piece.columns[column] }
      }
    }
  Canvas(
    Modifier.fillMaxSize().then(place).across(across, wide).held(
      piece,
      piece.cells.joinToString { it.text },
      hold,
      piece.laid,
    ) { at ->
      val inRow = at + Offset(across.at, 0f)
      piece.laid.zip(origins).firstNotNullOfOrNull { (cell, origin) -> cell.linkAt(inRow - origin) }
    },
  ) {
    for ((cell, origin) in piece.laid.zip(origins)) {
      drawText(cell, topLeft = origin - Offset(across.at, 0f))
    }
    val bottom = size.height - 0.5.dp.toPx()
    drawLine(line, Offset(0f, bottom), Offset(wide - across.at, bottom), 1.dp.toPx())
  }
}

private fun Modifier.across(across: Across, wide: Float): Modifier =
  with(across) { dragged() }.onSizeChanged { across.reaches((wide - it.width).roundToInt()) }

/** What a finger and TalkBack do with a row: `hold`, and the links of `texts`, found by `link`. */
@Composable
private fun Modifier.held(
  piece: Piece,
  said: String,
  hold: ((Offset) -> Unit)?,
  texts: List<TextLayoutResult> = emptyList(),
  link: (Offset) -> String? = { null },
): Modifier {
  val context = LocalContext.current
  val label = stringResource(R.string.actions)
  val links =
    remember(piece) {
      texts
        .map { it.layoutInput.text }
        .flatMap { text ->
          text.getStringAnnotations(LINK, 0, text.length).map {
            it.item to text.text.substring(it.start, it.end)
          }
        }
    }
  val open = links.map { (target, name) ->
    CustomAccessibilityAction(stringResource(R.string.open_link, name)) {
      openLink(context, target)
      true
    }
  }
  return pointerInput(piece, hold) {
      if (hold != null)
        detectTapGestures(
          onLongPress = hold,
          onTap = { at -> link(at)?.let { openLink(context, it) } },
        )
      else
        awaitEachGesture {
          val down = awaitFirstDown()
          // A tap elsewhere is for what the row stands in, such as an answer to choose.
          val target = link(down.position) ?: return@awaitEachGesture
          down.consume()
          waitForUpOrCancellation()?.let { up ->
            up.consume()
            openLink(context, target)
          }
        }
    }
    .semantics {
      text = AnnotatedString(said)
      customActions = open
      if (hold != null)
        onLongClick(label) {
          hold(Offset.Zero)
          true
        }
    }
}
