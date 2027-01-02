package dev.condr.companion.ui.chat

import dev.condr.companion.model.Conversation
import uniffi.condr_mobile.ChatFoot
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent

/** One row of the conversation's list. */
interface Line {
  /** Its own for as long as it is there, so the list stays where it is as others come. */
  val key: String
  /** Rows that look alike have the same. */
  val type: Any
    get() = this::class

  /** It is no part of what was said, and stands after what is on its way there too. */
  val trails: Boolean
    get() = false
}

/** A row the library gave, other than an answer, whose text is [Piece]s. */
class RowLine(val row: ChatRow) : Line {
  override val key = row.id
  override val type
    get() = row.content::class

  override fun equals(other: Any?) = other is RowLine && other.row === row

  override fun hashCode() = key.hashCode()
}

/**
 * What an answer's text is followed by: how much of it is not here, Copy, and how its Turn ended.
 */
data class AnswerEnd(val row: String, val foot: ChatFoot?, val cut: ULong?) : Line {
  override val key = "$row/end"
}

/** The conversation as rows of the list, its answers laid out by `layouts`. */
fun lines(conversation: Conversation, layouts: Layouts): List<Line> {
  val lines = ArrayList<Line>()
  // Under the card of changed files, where there is one.
  var end: AnswerEnd? = null
  fun flush() {
    end?.let(lines::add)
    end = null
  }
  for (row in conversation.rows) {
    val content = row.content
    if (content !is ChatRowContent.Files) flush()
    if (content is ChatRowContent.Answer) {
      lines.addAll(layouts.pieces(row.id, content.blocks))
      if (content.foot != null || content.cut != null)
        end = AnswerEnd(row.id, content.foot, content.cut)
    } else lines.add(RowLine(row))
  }
  flush()
  layouts.keep(conversation.rows.mapTo(HashSet()) { it.id })
  return lines
}
