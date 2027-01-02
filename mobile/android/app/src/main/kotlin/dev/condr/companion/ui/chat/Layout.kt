package dev.condr.companion.ui.chat

import androidx.compose.runtime.Immutable
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatBlockContent
import uniffi.condr_mobile.ChatColumn
import uniffi.condr_mobile.ChatInset
import uniffi.condr_mobile.ChatListMarker
import uniffi.condr_mobile.RichText
import uniffi.condr_mobile.TextStyle as Inline

// An answer's text is laid out here, off the main thread, and the page only draws it: laid out as
// it is drawn, a long answer would hold the main thread longer with every word (ADR 0115,
// docs/research/chat-phone-text-layout.md).

/** The most lines in one row of the list; more of the same text is another row. */
private const val MOST_LINES = 16

/** Enough characters for [MOST_LINES] lines on a phone. */
private const val WINDOW = 2_000

/** The space either side of the conversation. */
val MARGIN = 16.dp
private val INDENT = 24.sp
private val QUOTE = 14.dp
/** The space inside a code block and a table's cells. */
val INSIDE = 14.dp
val CELL = 7.dp

/** Past this a cell of a table takes a second line. */
private val WIDEST_CELL = 280.dp

/** The annotation a link's text carries, with where it goes. */
const val LINK = "link"

/** What text is laid out for: a width, the person's text size and the colours of the theme. */
@Immutable
data class Paper(
  val width: Int,
  val density: Density,
  val direction: LayoutDirection,
  val fonts: FontFamily.Resolver,
  val locales: LocaleList,
  val text: Color,
  val muted: Color,
  val link: Color,
  val behindCode: Color,
)

/** What stands left of a block: the quotes and list items it is in, in pixels. */
@Immutable data class Side(val text: Int, val quotes: List<Int>)

/** One row of a text: a few lines laid out, with the height they take. */
@Immutable
sealed class Piece : Line {
  /** The row of the conversation it is a part of. */
  abstract val row: String
  abstract val side: Side
  /** The space above, which is part of [height]. */
  abstract val above: Int
  abstract val height: Int

  class Text(
    override val key: String,
    override val row: String,
    override val side: Side,
    override val above: Int,
    override val height: Int,
    val style: TextStyle,
    val text: AnnotatedString,
    val laid: TextLayoutResult,
    /** The list item's mark, and how far left of the text it stands. */
    val marker: TextLayoutResult?,
    val said: String,
    val heading: Boolean,
  ) : Piece()

  /** What stands over a code block, whose whole text it copies. */
  class CodeHead(
    override val key: String,
    override val row: String,
    override val side: Side,
    override val above: Int,
    override val height: Int,
    val language: String,
    val code: String,
  ) : Piece()

  class Code(
    override val key: String,
    override val row: String,
    override val side: Side,
    override val height: Int,
    /** Scrolls together with every row of the same block. */
    val block: String,
    val text: String,
    val laid: TextLayoutResult,
    val last: Boolean,
  ) : Piece() {
    override val above = 0
  }

  class Table(
    override val key: String,
    override val row: String,
    override val side: Side,
    override val above: Int,
    override val height: Int,
    val block: String,
    val cells: List<RichText>,
    val laid: List<TextLayoutResult>,
    val columns: List<Int>,
    val align: List<ChatColumn>,
  ) : Piece()

  class Rule(
    override val key: String,
    override val row: String,
    override val side: Side,
    override val above: Int,
    override val height: Int,
  ) : Piece()
}

/**
 * Lays texts out for one [Paper], each block as rows of at most [MOST_LINES] lines, and keeps them:
 * of a text that grew only what is new is measured. Not for two threads at once.
 */
class Layouts(private val paper: Paper) {
  private class Laid(val block: ChatBlock, val above: Int, val pieces: List<Piece>)

  private class Text(val blocks: List<ChatBlock>, val laid: List<Laid>, val pieces: List<Piece>)

  private val texts = HashMap<String, Text>()
  private val measurer =
    TextMeasurer(paper.fonts, paper.locales, paper.density, paper.direction, cacheSize = 0)
  private val trim = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)
  private val body =
    TextStyle(
      color = paper.text,
      fontSize = 16.sp,
      lineHeight = 24.sp,
      lineHeightStyle = trim,
    )
  private val code =
    body.copy(fontSize = 13.sp, lineHeight = 19.sp, fontFamily = FontFamily.Monospace)
  private val cell = body.copy(fontSize = 14.sp, lineHeight = 20.sp)
  private val indent = with(paper.density) { INDENT.roundToPx() }

  /** How many texts were measured: what a piece of new text costs. */
  var measured = 0
    private set

  /** `blocks` of the conversation's `row`, as rows of the list. */
  fun pieces(row: String, blocks: List<ChatBlock>): List<Piece> {
    val old = texts[row]
    if (old != null && old.blocks === blocks) return old.pieces
    var before: ChatBlock? = null
    val laid = blocks.mapIndexed { index, block ->
      val above = if (before == null) 0 else px(gap(before, block))
      before = block
      val known = old?.laid?.getOrNull(index)?.takeIf { it.above == above }
      if (known != null && known.block == block) known
      else Laid(block, above, lay(row, block, above, known))
    }
    val pieces = laid.flatMap { it.pieces }
    texts[row] = Text(blocks, laid, pieces)
    return pieces
  }

  /** Forgets every text but those of `rows`. */
  fun keep(rows: Set<String>) {
    texts.keys.retainAll(rows)
  }

  private fun px(dp: Dp) = with(paper.density) { dp.roundToPx() }

  /** The space over `block`, which never moves again as the text goes on. */
  private fun gap(before: ChatBlock?, block: ChatBlock): Dp =
    when {
      block.content is ChatBlockContent.Heading -> 18.dp
      block.insets.lastOrNull() == ChatInset.LIST &&
        before?.insets?.contains(ChatInset.LIST) == true -> 4.dp
      before?.content is ChatBlockContent.Heading -> 6.dp
      else -> 10.dp
    }

  private fun side(block: ChatBlock): Side {
    var left = px(MARGIN)
    val quotes = ArrayList<Int>()
    for (inset in block.insets) {
      if (inset == ChatInset.QUOTE) {
        quotes.add(left)
        left += px(QUOTE)
      } else left += indent
    }
    return Side(left, quotes)
  }

  private fun lay(row: String, block: ChatBlock, above: Int, old: Laid?): List<Piece> {
    val key = "$row/${block.id}"
    val side = side(block)
    // Rows made for another place or another mark are not these.
    val rows =
      old
        ?.takeIf { it.block.insets == block.insets && it.block.marker == block.marker }
        ?.pieces
        .orEmpty()
    return when (val content = block.content) {
      is ChatBlockContent.Paragraph ->
        text(key, row, rich(content.text, body), body, side, above, block.marker, rows)
      is ChatBlockContent.Heading -> {
        val style = heading(content.level.toInt())
        text(key, row, rich(content.text, style), style, side, above, block.marker, rows)
      }
      is ChatBlockContent.Code -> code(key, row, content, side, above, rows)
      is ChatBlockContent.Table -> table(key, row, content, side, above, rows)
      is ChatBlockContent.Rule -> listOf(Piece.Rule(key, row, side, above, above + px(9.dp)))
    }
  }

  private fun heading(level: Int): TextStyle =
    when (level) {
      1 -> body.copy(fontSize = 22.sp, lineHeight = 30.sp, fontWeight = FontWeight.Bold)
      2 -> body.copy(fontSize = 19.sp, lineHeight = 27.sp, fontWeight = FontWeight.Bold)
      else -> body.copy(fontSize = 17.sp, lineHeight = 25.sp, fontWeight = FontWeight.SemiBold)
    }

  private fun rich(rich: RichText, style: TextStyle): AnnotatedString = buildAnnotatedString {
    append(rich.text)
    for (span in rich.spans) {
      val start = span.start.toInt().coerceAtMost(rich.text.length)
      val end = span.end.toInt().coerceIn(start, rich.text.length)
      when (val inline = span.style) {
        is Inline.Bold -> addStyle(SpanStyle(fontWeight = FontWeight.Bold), start, end)
        is Inline.Italic -> addStyle(SpanStyle(fontStyle = FontStyle.Italic), start, end)
        is Inline.Strikethrough ->
          addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), start, end)
        is Inline.Code ->
          addStyle(
            SpanStyle(
              fontFamily = FontFamily.Monospace,
              fontSize = 0.88.em,
              background = paper.behindCode,
            ),
            start,
            end,
          )
        // A path on the Device looks like text: the phone has nothing to open it with.
        is Inline.Link ->
          if (opens(inline.target)) {
            addStyle(SpanStyle(color = paper.link, fontWeight = style.fontWeight), start, end)
            addStringAnnotation(LINK, inline.target, start, end)
          }
      }
    }
  }

  private fun measure(text: AnnotatedString, style: TextStyle, width: Int, wraps: Boolean = true) =
    measurer
      .measure(
        // A line end that stays with its row would show as an empty line.
        if (text.endsWith('\n')) text.subSequence(0, text.length - 1) else text,
        style,
        softWrap = wraps,
        constraints = Constraints(maxWidth = width),
      )
      .also { measured += 1 }

  private fun text(
    key: String,
    row: String,
    text: AnnotatedString,
    style: TextStyle,
    side: Side,
    above: Int,
    marker: ChatListMarker?,
    old: List<Piece>,
  ): List<Piece> {
    val width = maxOf(paper.width - side.text - px(MARGIN), px(96.dp))
    val made = ArrayList<Piece>()
    var start = 0
    // A style may reach back over text that was here, so it is the styled text that is compared.
    for (piece in old.dropLast(1)) {
      if (piece !is Piece.Text || piece.style != style) break
      val end = start + piece.text.length
      if (end > text.length || text.subSequence(start, end) != piece.text) break
      made += piece
      start = end
    }
    do {
      var end = minOf(text.length, start + WINDOW)
      var laid = measure(text.subSequence(start, end), style, width)
      while (laid.lineCount <= MOST_LINES && end < text.length) {
        end = minOf(text.length, start + (end - start) * 2)
        laid = measure(text.subSequence(start, end), style, width)
      }
      if (laid.lineCount > MOST_LINES) {
        end = start + laid.getLineEnd(MOST_LINES - 1)
        laid = measure(text.subSequence(start, end), style, width)
      }
      val first = made.isEmpty()
      val mark = marker?.takeIf { first }?.let(::mark)
      val top = if (first) above else 0
      made +=
        Piece.Text(
          "$key/${made.size}",
          row,
          side,
          top,
          top + laid.size.height,
          style,
          text.subSequence(start, end),
          laid,
          mark?.let { measure(AnnotatedString(it), body.copy(color = paper.muted), indent * 4) },
          (mark?.let { "$it " } ?: "") + text.text.substring(start, end),
          heading = style != body,
        )
      start = end
    } while (start < text.length)
    return made
  }

  private fun mark(marker: ChatListMarker): String =
    when (marker) {
      is ChatListMarker.Bullet -> "•"
      is ChatListMarker.Number -> "${marker.number}."
      is ChatListMarker.Task -> if (marker.done) "☑" else "☐"
    }

  private fun code(
    key: String,
    row: String,
    block: ChatBlockContent.Code,
    side: Side,
    above: Int,
    old: List<Piece>,
  ): List<Piece> {
    val text = block.text.removeSuffix("\n")
    val kept = ArrayList<Pair<String, TextLayoutResult>>()
    var start = 0
    for (piece in old.dropLast(1)) {
      if (piece is Piece.CodeHead) continue
      if (piece !is Piece.Code || !text.startsWith(piece.text, start)) break
      kept += piece.text to piece.laid
      start += piece.text.length
    }
    do {
      var end = start
      repeat(MOST_LINES) {
        val next = text.indexOf('\n', end)
        end = if (next < 0) text.length else next + 1
      }
      val part = text.substring(start, end)
      kept += part to measure(AnnotatedString(part), code, Constraints.Infinity, wraps = false)
      start = end
    } while (start < text.length)
    val inside = px(INSIDE)
    val head =
      Piece.CodeHead(
        "$key/head",
        row,
        side,
        above,
        above + with(paper.density) { maxOf(40.dp.roundToPx(), 40.sp.roundToPx()) },
        block.language,
        text,
      )
    return kept.mapIndexedTo(arrayListOf<Piece>(head)) { index, (part, laid) ->
      val last = index == kept.lastIndex
      val known = old.getOrNull(index + 1) as? Piece.Code
      if (known != null && known.laid === laid && known.last == last) known
      else {
        val height = laid.size.height + if (last) inside else 0
        Piece.Code("$key/$index", row, side, height, key, part, laid, last)
      }
    }
  }

  private fun table(
    key: String,
    row: String,
    block: ChatBlockContent.Table,
    side: Side,
    above: Int,
    old: List<Piece>,
  ): List<Piece> {
    val rows = listOf(block.header) + block.rows
    val most = px(WIDEST_CELL)
    val laid = rows.mapIndexed { index, cells ->
      val known = old.getOrNull(index) as? Piece.Table
      if (known != null && known.cells == cells) known.laid
      else {
        val style = if (index == 0) cell.copy(fontWeight = FontWeight.SemiBold) else cell
        cells.map { measure(rich(it, style), style, most) }
      }
    }
    val inside = px(INSIDE)
    val columns =
      List(laid.maxOf { it.size }) { column ->
        laid.maxOf { it.getOrNull(column)?.size?.width ?: 0 } + 2 * inside
      }
    return laid.mapIndexed { index, cells ->
      val known = old.getOrNull(index) as? Piece.Table
      if (known != null && known.laid === cells && known.columns == columns) known
      else {
        val top = if (index == 0) above else 0
        val height = (cells.maxOfOrNull { it.size.height } ?: 0) + 2 * px(CELL)
        Piece.Table(
          "$key/$index",
          row,
          side,
          top,
          top + height,
          key,
          rows[index],
          cells,
          columns,
          block.columns,
        )
      }
    }
  }
}

/** Where the text of a list item's mark goes, so that it ends just before the item's. */
fun Piece.Text.markerAt(density: Density): Offset =
  with(density) { Offset(side.text - (marker?.size?.width ?: 0) - 8.dp.toPx(), above.toFloat()) }

/** A link to a Member of the group chat, whose name follows (ADR 0120). */
const val MEMBER_LINK = "condr-member:"

/** Whether the phone opens a link of an answer: a web or mail address or a Member, never a path. */
fun opens(target: String): Boolean =
  listOf("https://", "http://", "mailto:", MEMBER_LINK).any {
    target.startsWith(it, ignoreCase = true)
  }
