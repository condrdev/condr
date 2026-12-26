package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatPart

/**
 * What is being written to a Chat (ADR 0115), the same however often its page opens; every change
 * goes to `keep`.
 */
class Writing(draft: Draft, private val keepDraft: (Draft) -> Unit) {
  /** Outlives the Chat's page, so that nothing on its way is lost with it. */
  val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

  /** The Chat open for it. */
  var page: OpenChat? = null

  var typed by mutableStateOf(at(draft.text))
    private set

  /** Files and images that go before the text. */
  val attached = mutableStateListOf<Attachment>()
  private var named: List<DraftPart> = draft.named

  /** The messages on their way, first to last. */
  val sending = mutableStateListOf<Outgoing>()

  /** Counts how often the conversation or its queue changed. */
  private var moves = 0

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
    if (changed) keep()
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
    keep()
  }

  /** An attachment is on the Device now. */
  fun attachedChanged() = keep()

  fun remove(attachment: Attachment) {
    attached.remove(attachment)
    scope.launch(Dispatchers.IO) { attachment.dropCopy() }
    keep()
  }

  /** What is written, as a message that is about to be sent. */
  fun take(): List<ChatPart> {
    val parts = draft.parts()
    become(Draft())
    return parts
  }

  /** `parts` are on their way, and kept until they are there. */
  fun sends(parts: List<ChatPart>, queues: Boolean): Outgoing =
    Outgoing(parts, queues, moves).also {
      sending.add(it)
      keep()
    }

  /** `message` is there. It stays in sight until the conversation has it. */
  fun sent(message: Outgoing) {
    if (message.moves == moves) message.isThere = true else sending.remove(message)
    keep()
  }

  /** The conversation or its queue is not as it was. */
  fun moved() {
    moves += 1
    sending.removeAll { it.isThere }
  }

  /** `message` did not go. */
  fun giveBack(message: Outgoing) {
    sending.remove(message)
    giveBack(message.parts)
  }

  /** A message that was not sent, or was taken back, before what is written. */
  fun giveBack(parts: List<ChatPart>) {
    val going = attached.filter { it.part == null }
    become(draft.with(parts))
    attached.addAll(going)
    keep()
  }

  /** Its Device is no longer paired here. */
  fun forget() {
    scope.cancel()
    CoroutineScope(Dispatchers.IO).launch { attached.toList().forEach { it.dropCopy() } }
  }

  /** What is on its way is written again if the app ends before it is there. */
  private fun keep() =
    keepDraft(
      sending
        .filterNot { it.isThere }
        .foldRight(draft) { message, rest -> rest.with(message.parts) },
    )

  private fun become(draft: Draft) {
    named = draft.named
    attached.clear()
    draft.attached.mapTo(attached) { Attachment(it) }
    typed = at(draft.text)
  }

  private companion object {
    fun at(text: String) = TextFieldValue(text, TextRange(text.length))
  }
}

/** A message on its way to the Device. */
class Outgoing(
  val parts: List<ChatPart>,
  /** It joins the queue, not the conversation. */
  val queues: Boolean,
  /** What the conversation had moved to as it went. */
  val moves: Int,
) {
  var isThere = false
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

  /** How often the connection dropped it. */
  var drops = 0

  /** Why it did not go up. */
  var problem: String? by mutableStateOf(null)

  /** Removes the copy made to send it, with its directory. */
  fun dropCopy() {
    (source as? Source.Copy)?.file?.parentFile?.deleteRecursively()
  }
}
