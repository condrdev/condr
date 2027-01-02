package dev.condr.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.condr_mobile.ChatEarlier
import uniffi.condr_mobile.ChatFile
import uniffi.condr_mobile.ChatImage
import uniffi.condr_mobile.ChatPart
import uniffi.condr_mobile.MobileException

/** How often the connection may drop an attachment before the person is asked. */
private const val MOST_DROPS = 3

/** The images open over the page, from the one at [at] on. */
class Viewing(val images: List<ChatImage>, val at: Int)

/**
 * What a Chat (ADR 0115) and a group chat (ADR 0120) on screen have alike: how the library's
 * changes are taken, earlier pages, and a message being written with what goes with it. Every
 * member runs on the main thread. The library is read and waited on off it, and a refusal is
 * reported.
 */
abstract class OpenRoom(
  val ref: PaneRef,
  val writing: Writing,
  protected val report: (String) -> Unit,
  protected val waiting: CoroutineDispatcher,
  protected val reading: CoroutineDispatcher,
) {
  protected val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
  private val changes = Channel<Unit>(Channel.CONFLATED)
  private val taking = Mutex()

  /** Another object whenever its rows are not as they were. */
  abstract val conversation: Any

  /** What is shown is not yet all there is, or nothing is known yet. */
  abstract val updating: Boolean

  abstract val earlier: ChatEarlier

  /** Moves whenever a message goes out, for the list to follow it. */
  var sendings by mutableIntStateOf(0)
    protected set

  /** Moves whenever the phone has caught up, for what could not be fetched before. */
  var catchUps by mutableIntStateOf(0)
    private set

  /** The page's own, since the row they were opened from may go meanwhile. */
  var viewing: Viewing? by mutableStateOf(null)

  // The library's calls, which both have alike. Those that are not `suspend` block.

  /** Takes what is new from the library. */
  protected abstract suspend fun read()

  protected abstract fun left()

  protected abstract fun loadPage()

  protected abstract fun search(query: String): List<ChatFile>

  protected abstract fun fetch(image: String): ByteArray

  protected abstract fun upload(source: Attachment.Source, name: String?): ChatPart

  /** A row's text as it was written, for Copy and Select text. */
  abstract suspend fun text(row: String): String?

  /** Follows the library, once there is somewhere for it all to go. */
  protected fun enter() {
    writing.page = this
    scope.launch { for (change in changes) take() }
    changed()
  }

  /** The library has something new. */
  open fun changed() {
    changes.trySend(Unit)
  }

  private suspend fun take() = taking.withLock {
    val behind = updating
    read()
    if (behind && !updating) catchUps += 1
    if (!updating) uploadRest()
  }

  /** The page is gone: the phone no longer watches it. */
  open fun leave() {
    if (writing.page === this) writing.page = null
    scope.cancel()
    left()
  }

  protected suspend fun <T> ask(call: () -> T): T {
    try {
      return withContext(waiting) { call() }
    } finally {
      changed()
    }
  }

  protected fun act(call: () -> Unit) {
    scope.launch {
      try {
        ask(call)
      } catch (failure: MobileException) {
        failure.message?.let(report)
      }
    }
  }

  /** For what is nowhere else meanwhile: leaving the page does not lose a message on its way. */
  protected fun moving(message: suspend () -> Unit) {
    writing.scope.launch {
      try {
        message()
      } catch (failure: MobileException) {
        failure.message?.let(report)
      }
    }
  }

  // Reading

  /** Whether the page before the first row is on its way. */
  private var bringing = false

  /** Moves whenever such a page came, one without a row of its own too. */
  var earlierPages by mutableIntStateOf(0)
    private set

  /** Why it did not come, until it is asked for again. */
  var earlierProblem: String? by mutableStateOf(null)
    private set

  fun loadEarlier() {
    if (bringing) return
    bringing = true
    earlierProblem = null
    scope.launch {
      try {
        ask { loadPage() }
        take()
        earlierPages += 1
      } catch (failure: MobileException) {
        earlierProblem = failure.message.orEmpty()
      } finally {
        bringing = false
      }
    }
  }

  /** The files that fit what follows an `@`; none where they cannot be had. */
  suspend fun files(query: String): List<ChatFile> =
    try {
      withContext(waiting) { search(query) }
    } catch (_: MobileException) {
      emptyList()
    }

  suspend fun image(id: String): ByteArray = withContext(waiting) { fetch(id) }

  // What goes with a message

  /** It may be ready only after the page was left, or opened again. */
  fun attach(attachment: Attachment) {
    writing.attach(attachment)
    val open = writing.page ?: this
    if (!open.updating) open.upload(attachment)
  }

  /** One that did not go up, once more. */
  fun attachAgain(attachment: Attachment) {
    attachment.drops = 0
    upload(attachment)
  }

  /** Choosing a photo leaves the app, whose connections end meanwhile (ADR 0040). */
  private fun uploadRest() =
    writing.allAttached.filter { it.part == null && it.problem == null }.forEach(::upload)

  private fun upload(attachment: Attachment) {
    val source = attachment.source ?: return
    if (attachment.goingUp) return
    attachment.goingUp = true
    attachment.problem = null
    writing.scope.launch {
      try {
        val part =
          withContext(waiting) {
            upload(source, attachment.name).also {
              if (source is Attachment.Source.Copy) attachment.dropCopy()
            }
          }
        attachment.part = DraftPart.of(part)
        writing.attachedChanged()
      } catch (failure: MobileException) {
        attachment.drops += 1
        if (failure !is MobileException.Connection || attachment.drops == MOST_DROPS)
          attachment.problem = failure.message
      } finally {
        attachment.goingUp = false
      }
      // One the connection dropped goes up again as soon as the open page has caught up.
      writing.page?.changed()
    }
  }
}
