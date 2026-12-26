package dev.condr.companion.ui.chat

import dev.condr.companion.model.Conversation
import uniffi.condr_mobile.ChatMarker
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent
import uniffi.condr_mobile.TurnOutcome

/** One row of the conversation's list. */
interface Line {
  /** Its own for as long as it is there, so the list stays where it is as others come. */
  val key: String
}

/** A row the library gave, other than an answer, whose text is [Piece]s. */
class RowLine(val row: ChatRow) : Line {
  override val key = row.id

  override fun equals(other: Any?) = other is RowLine && other.row === row

  override fun hashCode() = key.hashCode()
}

/** What an answer that has ended is followed by: Copy, and when it ended. */
data class AnswerEnd(val row: String, val at: ULong?, val cut: ULong?) : Line {
  override val key = "$row/end"
}

/** The conversation as rows of the list, its answers laid out by `layouts`. */
fun lines(conversation: Conversation, layouts: Layouts): List<Line> {
  val lines = ArrayList<Line>()
  var endedAt: ULong? = null
  // Under the card of changed files, where there is one.
  var end: AnswerEnd? = null
  // Who interrupted a Turn says that it was; its outcome would say it again.
  var interrupted = false
  fun flush() {
    end?.let(lines::add)
    end = null
  }
  for (row in conversation.rows) {
    val content = row.content
    if (content !is ChatRowContent.Files) flush()
    when (content) {
      is ChatRowContent.Answer -> {
        lines.addAll(layouts.pieces(row.id, content.blocks))
        if (!content.running) end = AnswerEnd(row.id, endedAt, content.cut)
        continue
      }
      is ChatRowContent.Steps -> {
        endedAt = content.endedAt
        // Only a question or a to-do list: nothing for a drawer.
        if (content.count == 0u && content.endedAt == null) continue
      }
      is ChatRowContent.Message -> {
        endedAt = null
        interrupted = false
      }
      is ChatRowContent.Marker -> if (content.kind == ChatMarker.INTERRUPTED) interrupted = true
      is ChatRowContent.Outcome ->
        if (interrupted && content.outcome == TurnOutcome.INTERRUPTED && !content.goesOn) continue
      else -> {}
    }
    lines.add(RowLine(row))
  }
  flush()
  layouts.keep(conversation.rows.mapTo(HashSet()) { it.id })
  return lines
}
