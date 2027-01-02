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
import uniffi.condr_mobile.GroupReplied

/**
 * What is being written to a Chat (ADR 0115) or a group chat (ADR 0120), the same however often its
 * page opens; every change goes to `keep`.
 */
class Writing(draft: Draft, private val keepDraft: (Draft) -> Unit) {
  /** Outlives the page, so that nothing on its way is lost with it. */
  val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

  /** What is open for it. */
  var page: OpenRoom? = null

  var typed by mutableStateOf(at(draft.text))
    private set

  /** The message whose place this takes once it is sent; none for one that goes at the end. */
  var edit: Edit? by mutableStateOf(null)
    private set

  /** The message of a group chat that this replies to (ADR 0120). */
  var reply: GroupReplied? by mutableStateOf(null)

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

  private val written: Written
    get() = Written(typed, named, attached.toList())

  /** As it stands, without what has not gone up yet. */
  val draft: Draft
    get() = written.draft

  /** What goes with it, and with what was put aside. */
  val allAttached: List<Attachment>
    get() = attached + edit?.aside?.attached.orEmpty()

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

  /** Writes an `@` where the cursor is, for what it names to be chosen. */
  fun name() {
    val at = typed.selection.end
    val before = typed.text.take(at)
    if (completing(before, at)?.sign == '@') return
    val sign = if (before.isEmpty() || before.last().isWhitespace()) "@" else " @"
    type(TextFieldValue(before + sign + typed.text.drop(at), TextRange(at + sign.length)))
  }

  /** Puts `file` where the `@` that asked for it stands. */
  fun name(at: Completing, file: ChatFile) {
    val part =
      DraftPart(if (file.folder) DraftPart.Kind.FOLDER else DraftPart.Kind.REFERENCE, file.path)
    named = named.filter { it != part } + part
    replace(at.range, part.name + " ")
  }

  /** Names a Member there, whom a file or folder chosen before may be called like. */
  fun name(at: Completing, member: String) {
    named = named.filter { it.id != member }
    replace(at.range, "@$member ")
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

  /** What is written, as a message that is about to be sent; what was put aside is back. */
  fun take(): List<ChatPart> {
    val parts = draft.parts()
    if (edit == null) become(Written(Draft())) else leaveEdit()
    return parts
  }

  /** Has the message in `row` written anew, from `parts`; what is written is put aside. */
  fun edit(row: String, parts: List<ChatPart>) {
    val aside = edit?.aside ?: written
    if (edit != null) dropCopies()
    edit = Edit(row, aside)
    become(Written(Draft.of(parts)))
  }

  /** Goes on with what was put aside, as if nothing had been edited. */
  fun leaveEdit() {
    val aside = edit?.aside ?: return
    dropCopies()
    edit = null
    become(aside)
  }

  /** `parts` are on their way, and kept until they are there. */
  fun sends(parts: List<ChatPart>, queues: Boolean, reply: GroupReplied? = null): Outgoing =
    Outgoing(parts, queues, reply, moves).also {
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
    giveBack(message.parts, message.reply)
  }

  /**
   * A message that was not sent, or was taken back, before what is written: not the one that is
   * edited, with which it would be thrown away.
   */
  fun giveBack(parts: List<ChatPart>, reply: GroupReplied? = null) {
    if (reply != null) this.reply = this.reply ?: reply
    val edit = edit
    if (edit == null) become(written.with(parts)) else edit.aside = edit.aside.with(parts)
    keep()
  }

  /** Its Device is no longer paired here. */
  fun forget() {
    scope.cancel()
    CoroutineScope(Dispatchers.IO).launch { allAttached.forEach { it.dropCopy() } }
  }

  /**
   * What is on its way is written again if the app ends before it is there. A message that is
   * edited stands in the conversation, so what was put aside is all there is to keep.
   */
  private fun keep() =
    keepDraft(
      sending
        .filterNot { it.isThere }
        .foldRight(edit?.aside?.draft ?: draft) { message, rest -> rest.with(message.parts) },
    )

  private fun become(written: Written) {
    named = written.named
    attached.clear()
    attached.addAll(written.attached)
    // The keyboard composes nothing in it yet.
    typed = written.typed.copy(composition = null)
  }

  /** What went with the message that is edited goes with nothing any more. */
  private fun dropCopies() {
    val gone = attached.toList()
    scope.launch(Dispatchers.IO) { gone.forEach { it.dropCopy() } }
  }
}

private fun at(text: String) = TextFieldValue(text, TextRange(text.length))

/** All there is of a message being written, its attachments as far as they have got. */
class Written(
  val typed: TextFieldValue,
  /** What `@` in the text stands for. */
  val named: List<DraftPart>,
  val attached: List<Attachment>,
) {
  constructor(
    draft: Draft,
  ) : this(at(draft.text), draft.named, draft.attached.map { Attachment(it) })

  /** Without what has not gone up yet. */
  val draft: Draft
    get() = Draft(typed.text, named, attached.mapNotNull { it.part })

  /** A message given back, before what is written already. */
  fun with(back: List<ChatPart>): Written {
    val whole = Written(draft.with(back))
    return Written(whole.typed, whole.named, whole.attached + attached.filter { it.part == null })
  }
}

/** A message that is written anew in its own place (ADR 0115). */
class Edit(
  /** Its row in the conversation. */
  val row: String,
  /** What was being written before. */
  var aside: Written,
) {
  /** What the Agent left running, which ends once this is sent; none until the Device said so. */
  var ends: String? by mutableStateOf(null)
}

/** A message on its way to the Device. */
class Outgoing(
  val parts: List<ChatPart>,
  /** It joins the queue, not the conversation. */
  val queues: Boolean,
  val reply: GroupReplied?,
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
