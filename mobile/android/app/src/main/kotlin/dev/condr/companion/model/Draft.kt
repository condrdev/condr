package dev.condr.companion.model

import kotlinx.serialization.Serializable
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatPart

/** A message being written, as the phone keeps it until it is sent (ADR 0115). */
@Serializable
data class Draft(
  val text: String = "",
  /** What `@` in the text stands for. */
  val named: List<DraftPart> = emptyList(),
  /** What goes before the text: images, and files of this phone. */
  val attached: List<DraftPart> = emptyList(),
) {
  val isEmpty: Boolean
    get() = text.isBlank() && attached.isEmpty()

  /** The message: images and files, then the text, cut where a name `@` gave stands in it. */
  fun parts(): List<ChatPart> = attached.map { it.part } + textParts()

  private fun textParts(): List<ChatPart> {
    val text = text.trim()
    val names = named.associateBy { it.name }.toList().sortedByDescending { it.first.length }
    val parts = ArrayList<ChatPart>()
    var from = 0
    var at = text.indexOf('@')
    while (at >= 0) {
      val hit = names.firstOrNull { (name, _) -> text.startsWith(name, at) && ends(text, at, name) }
      if (hit != null) {
        if (at > from) parts.add(ChatPart.Text(text.substring(from, at)))
        parts.add(hit.second.part)
        from = at + hit.first.length
      }
      at = text.indexOf('@', maxOf(at + 1, from))
    }
    if (from < text.length) parts.add(ChatPart.Text(text.substring(from)))
    return parts
  }

  /** Whether the path stops there: `@src/app` is not in `@src/apple` nor in `@src/app.rs`. */
  private fun ends(text: String, at: Int, name: String): Boolean {
    val next = text.getOrNull(at + name.length) ?: return true
    if (next == '.') return text.getOrNull(at + name.length + 1)?.inPath() != true
    return !next.inPath()
  }

  /** A message given back, before what is written already. */
  fun with(back: List<ChatPart>): Draft {
    val given = of(back)
    return Draft(
      listOf(given.text, text).filter { it.isNotBlank() }.joinToString("\n"),
      given.named + named,
      given.attached + attached,
    )
  }

  companion object {
    fun of(parts: List<ChatPart>): Draft {
      val text = StringBuilder()
      val named = ArrayList<DraftPart>()
      val attached = ArrayList<DraftPart>()
      for (part in parts) {
        when {
          part is ChatPart.Text -> text.append(part.text)
          part is ChatPart.Mention -> text.append(part.text)
          part is ChatPart.Image || (part is ChatPart.File && text.isBlank()) ->
            attached.add(DraftPart.of(part))
          else -> {
            val piece = DraftPart.of(part)
            named.add(piece)
            text.append(piece.name)
          }
        }
      }
      return Draft(text.toString(), named, attached)
    }
  }
}

private fun Char.inPath() =
  this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9' || this in "_-/"

/** A [ChatPart] that is no text, in a form the phone can keep. */
@Serializable
data class DraftPart(
  val kind: Kind,
  /** The path, or the image's id. */
  val id: String,
  val label: String? = null,
  val mime: String = "",
  val bytes: Long = 0,
) {
  enum class Kind {
    REFERENCE,
    FOLDER,
    FILE,
    IMAGE,
  }

  /** What stands for it in the text. */
  val name: String
    get() = "@$id"

  val part: ChatPart
    get() =
      when (kind) {
        Kind.REFERENCE -> ChatPart.Reference(id, folder = false)
        Kind.FOLDER -> ChatPart.Reference(id, folder = true)
        Kind.FILE -> ChatPart.File(id)
        Kind.IMAGE -> ChatPart.Image(ChatImage(id, mime, label, bytes.toULong()))
      }

  companion object {
    fun of(part: ChatPart): DraftPart =
      when (part) {
        is ChatPart.Reference ->
          DraftPart(if (part.folder) Kind.FOLDER else Kind.REFERENCE, part.path)
        is ChatPart.File -> DraftPart(Kind.FILE, part.path, fileName(part.path))
        is ChatPart.Image ->
          DraftPart(
            Kind.IMAGE,
            part.image.id,
            part.image.name,
            part.image.mime,
            part.image.bytes.toLong(),
          )
        is ChatPart.Text,
        is ChatPart.Mention -> error("text stays text")
      }
  }
}

/** The last name in a path of any system. */
fun fileName(path: String): String =
  path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\')

/** The `/` or `@` under the cursor, and where it and what follows it stand. */
data class Completing(val sign: Char, val range: IntRange, val query: String)

/**
 * What the text before `cursor` asks to complete: a `/` that begins it, or an `@` that begins a
 * word. Chinese and Japanese put no space before it; an address has a Latin name there.
 */
fun completing(text: String, cursor: Int): Completing? {
  val before = text.take(cursor)
  if (before.startsWith('/') && before.none { it.isWhitespace() })
    return Completing('/', 0 until cursor, before.drop(1))
  val at = before.lastIndexOf('@')
  if (at < 0) return null
  val last = before.getOrNull(at - 1)
  if (last != null && (last.inPath() && last != '/' || last in ".+@")) return null
  val query = before.substring(at + 1)
  if (query.any { it.isWhitespace() }) return null
  return Completing('@', at until cursor, query)
}
