package dev.condr.companion.model

import uniffi.condr_mobile.ChatBlock
import uniffi.condr_mobile.ChatChanges
import uniffi.condr_mobile.ChatRow
import uniffi.condr_mobile.ChatRowContent

/** A Chat's rows, first to last, as the library last gave them (ADR 0115). */
class Conversation(val rows: List<ChatRow> = emptyList()) {
  /** What `changes` make of it. Rows and blocks they do not name stay the same objects. */
  fun after(changes: ChatChanges): Conversation {
    if (changes.order == null && changes.rows.isEmpty() && changes.grown.isEmpty()) return this
    val known = rows.associateByTo(HashMap()) { it.id }
    for (row in changes.rows) known[row.id] = row
    for (growth in changes.grown) {
      val answer = known[growth.id]?.content as? ChatRowContent.Answer ?: continue
      val blocks: List<ChatBlock> = answer.blocks.take(growth.keep.toInt()) + growth.blocks
      known[growth.id] =
        ChatRow(
          growth.id,
          ChatRowContent.Answer(blocks, growth.running, growth.cut, growth.forks),
        )
    }
    return Conversation((changes.order ?: rows.map { it.id }).mapNotNull(known::get))
  }
}
