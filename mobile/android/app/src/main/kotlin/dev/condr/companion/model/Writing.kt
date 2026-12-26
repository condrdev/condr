package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.io.File
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatPart

/** What is being written to a Chat (ADR 0115); every change goes to `keep`. */
class Writing(draft: Draft, private val keep: (Draft) -> Unit) {
  var typed by mutableStateOf(at(draft.text))
    private set

  /** Files and images that go before the text. */
  val attached = mutableStateListOf<Attachment>()
  private var named: List<DraftPart> = draft.named

  init {
    draft.attached.mapTo(attached) { Attachment(it) }
  }

  /** As it stands, without what has not gone up yet. */
  val draft: Draft
    get() = Draft(typed.text, named, attached.mapNotNull { it.part })

  val isEmpty: Boolean
    get() = typed.text.isBlank() && attached.isEmpty()

  /** Everything chosen is on the Device. */
  val isWhole: Boolean
    get() = attached.all { it.part != null }

  fun type(value: TextFieldValue) {
    val changed = value.text != typed.text
    typed = value
    if (changed) keep(draft)
  }

  fun set(text: String) = type(at(text))

  /** Puts `file` where the `@` that asked for it stands. */
  fun name(at: Completing, file: ChatFile) {
    val part =
      DraftPart(if (file.folder) DraftPart.Kind.FOLDER else DraftPart.Kind.REFERENCE, file.path)
    named = named.filter { it != part } + part
    replace(at.range, part.name + " ")
  }

  /** Puts `text` in place of `range`, the cursor after it. */
  fun replace(range: IntRange, text: String) {
    val before = typed.text.take(range.first) + text
    type(
      TextFieldValue(
        before + typed.text.drop(range.last + 1).trimStart(),
        TextRange(before.length),
      ),
    )
  }

  fun attach(attachment: Attachment) {
    attached.add(attachment)
    keep(draft)
  }

  /** `attachment` is on the Device now, or gone. */
  fun attachedChanged() = keep(draft)

  fun remove(attachment: Attachment) {
    attached.remove(attachment)
    keep(draft)
  }

  /** The message as it is sent; nothing of it stays here. */
  fun take(): List<ChatPart> {
    val parts = draft.parts()
    become(Draft())
    return parts
  }

  /** A message that was not sent, or was taken back, before what is written. */
  fun giveBack(parts: List<ChatPart>) {
    val going = attached.filter { it.part == null }
    become(draft.with(parts))
    attached.addAll(going)
  }

  private fun become(draft: Draft) {
    named = draft.named
    attached.clear()
    draft.attached.mapTo(attached) { Attachment(it) }
    typed = at(draft.text)
    keep(draft)
  }

  private companion object {
    fun at(text: String) = TextFieldValue(text, TextRange(text.length))
  }
}

/** An image or a file chosen for a message, on its way to the Device or there. */
class Attachment
private constructor(
  val name: String?,
  val source: Source?,
  part: DraftPart?,
  val isImage: Boolean,
) {
  /** On this phone. */
  sealed interface Source {
    class Picture(val jpeg: ByteArray) : Source

    class Copy(val file: File) : Source
  }

  constructor(
    part: DraftPart,
  ) : this(
    part.label,
    null,
    part,
    part.kind == DraftPart.Kind.IMAGE,
  )

  constructor(name: String?, source: Source) : this(name, source, null, source is Source.Picture)

  /** What the message names, once it is on the Device. */
  var part by mutableStateOf(part)

  var goingUp = false

  /** Why it did not go up. */
  var problem: String? by mutableStateOf(null)
}
